//! `POST /api/questions`: a member's question for the decider of the task its window holds
//! (the chief, or the lead that gave it), which the member's task waits on; and a coordinator's
//! question to another coordinator it names (`cf ask @lead-1 "…"`) or of fact to the window of a
//! member's task it does not decide (`cf ask T-31 "…"`), on which nothing waits (design `leads`,
//! section 8). A coordinator's first word, or the `to` its `cf` sends where the words came from
//! standard input or a file, is read for that name; with none it asks the human in its own
//! terminal, and is refused. A chief of a project that never had a lead is refused that way
//! before the body is read, as it always was. A member's words are never read for a name: a
//! `to` from one is its words' first. The door waiting for a member's answer is
//! [`super::door`]. A window the pause has not stopped yet is still on its task, and its question
//! is about it, born with its door shut when the turn that asks is an old one.

use cf_ledger::{Address, NewQuestion, QuestionTo};
use cf_proto::seat::Seat;
use serde_json::{json, Value};

use super::{Answer, Caller, Context, Failure, Request};
use crate::api::views::{value, MessageSummary};

/// The refusal of a coordinator's question that names nobody on the board.
fn ask_in_your_terminal() -> Failure {
    Failure::refuse(
        403,
        "ask-in-your-terminal",
        "ask the human here in your terminal: they read and answer you there",
    )
}

pub(super) async fn ask(
    context: &Context,
    caller: &Caller,
    mut request: Request,
) -> Result<Answer, Failure> {
    // The human works with the chief in its terminal and is asked there; a project that never
    // had a lead has nobody else a coordinator could name.
    let coordinates = caller.participant.seat().coordinates();
    if coordinates
        && !caller
            .project
            .participants
            .iter()
            .any(|participant| participant.seat() == Seat::Lead)
    {
        return Err(ask_in_your_terminal());
    }
    let mut body = request.json().await?;
    // The window can close while the request body is in flight. A newly opened
    // window of the same session must not inherit this request.
    if context.credentials.resolve(request.bearer()).is_none() {
        return Err(Failure::refuse(
            409,
            "question-window-closed",
            "this window closed before its question could be placed",
        ));
    }
    if coordinates {
        return ask_named(context, caller, &body);
    }
    // A member's `to` is the first of its words, as written.
    if let Some(to) = body.get("to").and_then(Value::as_str).map(str::to_owned) {
        let words = body.get("body").and_then(Value::as_str).unwrap_or_default();
        body.insert("body".into(), json!(format!("{to} {words}")));
    }
    let asked = context.ledger.borrow_mut().ask_from_window(
        caller.project.id,
        caller.participant.id,
        &NewQuestion {
            from: Some(caller.participant.handle.clone()),
            // Not read: the question goes to its bound task's decider.
            to: String::new(),
            body: body.get("body").and_then(Value::as_str).map(str::to_owned),
            task: None,
            questions: body.get("questions").cloned(),
            urgent: false,
        },
        &QuestionTo::TaskGiver,
        caller.question_holding,
        caller.question_launch_task,
        cf_ledger::QuestionStamp {
            // When the asking process began, on the machine's own clock.
            asked_at: body
                .get(cf_proto::questions::ASKED_AT)
                .and_then(Value::as_i64)
                .filter(|at| *at > 0),
            idle_generation: caller.question_idle_generation,
        },
    )?;
    (context.kick)();
    Ok(Answer::created(
        json!({ "message": value(&MessageSummary::from(&asked))? }),
    ))
}

/// A coordinator's question: to the one its first word (or its `to`) names, or of fact to the
/// window of the task it names; naming nobody, refused as the chief's always was.
fn ask_named(
    context: &Context,
    caller: &Caller,
    body: &serde_json::Map<String, Value>,
) -> Result<Answer, Failure> {
    let words = body.get("body").and_then(Value::as_str).unwrap_or_default();
    let (word, text) = match body.get("to").and_then(Value::as_str) {
        Some(to) => (to, words),
        None => first_word(words),
    };
    let address =
        context
            .ledger
            .borrow()
            .mail_address(caller.project.id, caller.participant.id, word)?;
    let (asked, mail) = match address {
        None => return Err(ask_in_your_terminal()),
        Some(Address::Task(number)) => {
            let window = &context.fact_window;
            let asked = context.ledger.borrow_mut().ask_fact(
                caller.project.id,
                caller.participant.id,
                number,
                text,
                &|participant, number| window(participant, number),
            )?;
            (asked, "fact")
        }
        Some(to) => {
            let asked = context.ledger.borrow_mut().ask_named(
                caller.project.id,
                caller.participant.id,
                &to,
                text,
            )?;
            (asked, "named")
        }
    };
    (context.kick)();
    Ok(Answer::created(json!({
        "message": value(&MessageSummary::from(&asked))?,
        "mail": mail,
    })))
}

/// The first word of `words` and what follows it, the one blank that ends the word left out:
/// the rest is as it was written, its lines and its indents kept.
pub(super) fn first_word(words: &str) -> (&str, &str) {
    match words
        .char_indices()
        .find(|(_, character)| character.is_whitespace())
    {
        Some((at, blank)) => (&words[..at], &words[at + blank.len_utf8()..]),
        None => (words, ""),
    }
}

/// The questions of fact to the caller's window that may go no more, cancelled before it reads
/// its inbox or says what it read: a later window of a member is never given one meant for an
/// earlier.
pub(super) fn settle_facts(context: &Context, caller: &Caller) -> Result<(), Failure> {
    if !caller.participant.seat().is_member() {
        return Ok(());
    }
    let window = &context.fact_window;
    let participant = caller.participant.id;
    let cancelled = context
        .ledger
        .borrow_mut()
        .cancel_stale_facts(participant, &|number| window(participant, number))?;
    if !cancelled.is_empty() {
        (context.changed)();
    }
    Ok(())
}

/// A member's window with no task in progress, whose task was cancelled under
/// it: whatever it still sends about that task goes nowhere, and it is told
/// why. Its result is refused by the ledger, as any result for a task that is
/// not working.
pub(super) fn refuse_cancelled(context: &Context, caller: &Caller) -> Result<(), Failure> {
    let last = context.ledger.borrow().last_task(caller.participant.id)?;
    match last {
        Some(thread) if thread.task.state == "cancelled" => Err(Failure::refuse(
            409,
            "task-cancelled",
            format!(
                "T-{} is cancelled: nothing more of it goes to @{}",
                thread.task.number, thread.task.requester
            ),
        )),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests;
