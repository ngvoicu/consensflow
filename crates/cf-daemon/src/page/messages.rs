//! The human's messages: the notes read, and what waits for approval sent or
//! declined.

use cf_engine::require_open;
use cf_ledger::model::{parse_text, MAX_BODY};
use serde_json::Value;

use super::body::{one, Body, Fields, Said};
use super::Page;

/// The human, as the ledger is told who decided.
const HUMAN: &str = "human";

/// `message.read`.
pub(super) async fn read(page: &Page, body: Body<'_>) -> Result<Fields, Said> {
    let message = page.ledger.borrow_mut().mark_read(body.whole("message")?)?;
    one("message", message)
}

/// `message.approve`: nothing is passed on in a closed project.
pub(super) async fn approve(page: &Page, body: Body<'_>) -> Result<Fields, Said> {
    let id = body.whole("message")?;
    let waiting = page.ledger.borrow().message(id)?;
    if let Some(waiting) = waiting {
        if let Some(project) = page.ledger.borrow().project(waiting.project_id)? {
            require_open(&project)?;
        }
    }
    // A feature's landing held at the gate lands by its approval, which the engine does.
    if page.ledger.borrow().is_held_landing(id)? {
        let message = page.engine.approve_landing(id).await?;
        return one("message", message);
    }
    let message = page.ledger.borrow_mut().approve_message(id, HUMAN)?;
    one("message", message)
}

/// `message.decline`.
pub(super) async fn decline(page: &Page, body: Body<'_>) -> Result<Fields, Said> {
    let message = page
        .ledger
        .borrow_mut()
        .decline_message(body.whole("message")?, HUMAN)?;
    one("message", message)
}

/// `question.answer`: `{ project, message, words }` (leads step 23b): the person answers a
/// question put to them, as the project named: its human is the one who answers, never anyone
/// the message or the page names. A question of another project, a message that is no question
/// and one that is not there are one refusal, which names neither the other project nor whom it
/// was put to; one put to someone else in this project is not the person's. Then the ledger's
/// answer, in the same borrow: a question held at the gate, answered, withdrawn, moved or whose
/// window closed is refused in its words. Words that are no text, blank or longer than a message,
/// and a closed project, are refused. Answered: `{}`, the answer on its way to the asker.
pub(super) async fn answer(page: &Page, body: Body<'_>) -> Result<Fields, Said> {
    let project = body.whole("project")?;
    let id = body.whole("message")?;
    let words = parse_text(body.get("words"), "words", MAX_BODY)?;
    let mut ledger = page.ledger.borrow_mut();
    let missing = || Said(format!("no question m-{id} in this project"));
    let found = ledger.project(project)?.ok_or_else(missing)?;
    let human = found
        .participants
        .iter()
        .find(|participant| participant.role == HUMAN)
        .map(|participant| participant.id)
        .ok_or_else(missing)?;
    let question = ledger
        .message(id)?
        .filter(|message| message.kind == "question" && message.project_id == project)
        .ok_or_else(missing)?;
    require_open(&found)?;
    if question.recipient_id != human {
        return Err(not_yours());
    }
    if question.state == "gated" {
        return Err(Said(format!(
            "m-{id} waits at the gate: approve or decline it first"
        )));
    }
    match ledger.answer(id, human, Some(&Value::String(words)), None) {
        Ok(_) => Ok(Fields::new()),
        Err(refused) if refused.code() == Some("not-your-question") => Err(not_yours()),
        Err(refused) => Err(refused.into()),
    }
}

/// A question in this project put to someone else: the page's words; the ledger and the agents'
/// API keep `not-your-question`.
fn not_yours() -> Said {
    Said::from("the question was not put to you")
}
