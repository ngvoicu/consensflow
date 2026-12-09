//! `GET /api/history`: a page of the calling coordinator's own history (a coordinator the
//! person switched to another harness reads what the person and its earlier windows said), and
//! which writes down that it was read. Whose history is read is the caller's, by its token's
//! participant id, and nothing in the request names another.

use cf_base::js;
use cf_base::refusal::Refusal;
use cf_engine::handoff::{history_page_for, may_read, Reader};
use cf_ledger::{LedgerError, MessageView};
use cf_proto::cf_word::CfWord;

use super::{Answer, Caller, Context, Failure, Request};
use crate::api::views::value;
use crate::api::waits::Waits;

/// The largest whole number a page may be and still be written down as it
/// was asked for: a double holds no more exactly.
const MOST_EXACT: f64 = 9_007_199_254_740_991.0;

pub(super) async fn handle(
    context: &Context,
    caller: &Caller,
    request: Request,
) -> Result<Answer, Failure> {
    // A coordinator's own: a member has none, and is refused in the words a project with a
    // chief and no lead has always given it, before anything is read or written down.
    if !caller.participant.seat().coordinates() {
        return Err(Failure::refuse(
            403,
            "not-the-chief",
            "the chief's history is the chief's to read",
        ));
    }
    // `Number(page ?? '1')`: a page that is no number reads as NaN, and is
    // no page of any history.
    let page = js::number(request.param("page").unwrap_or("1"));
    let find = request.param("find").filter(|find| !find.is_empty());
    let tools = request.param("tools") == Some("1");
    // The commands the page names start with the `cf` of the window that reads it, which
    // its `cf history` says (`CONSENSFLOW_CF`): the page is as long as they make it.
    let cf = request
        .param("cf")
        .and_then(CfWord::of_word)
        .unwrap_or_else(CfWord::bare);
    let project = caller.project.id;
    let reader = &caller.participant;
    let history = context
        .ledger
        .borrow()
        .coordinator_history(project, caller.participant.id)?;
    // A line may name any number: only a message the reader sent or received is read out, and
    // of one that waits for the Resume, none of its text ([`Waits`]).
    let waits = Waits::now(context, caller)?;
    let message = |id: i64| -> Result<Option<MessageView>, Refusal> {
        let found = context.ledger.borrow().message(id).map_err(refused)?;
        Ok(found
            .filter(|found| may_read(found, reader))
            .map(|found| waits.shown(found)))
    };
    let shown = history_page_for(
        Reader::of(reader),
        &history,
        &message,
        page,
        find,
        tools,
        &cf,
    )?;
    context.ledger.borrow_mut().coordinator_history_read(
        project,
        caller.participant.id,
        written_page(page),
        find,
        tools,
    )?;
    Ok(Answer::ok(value(&shown)?))
}

/// What a failed lookup says, as the API says any failure: a refusal as it
/// was, and anything else as 500 `internal`.
fn refused(failed: LedgerError) -> Refusal {
    match Failure::from(failed) {
        Failure::Refused(refusal) => refusal,
        Failure::Internal(words) => Refusal::with_status("internal", words, 500),
    }
}

/// The page the ledger writes down. A history with nothing in it answers
/// whatever page was asked for, and Node wrote it down as it was (`null` for
/// the page of `abc`); the ledger writes whole numbers, so a page that is none
/// is written as the page the answer was, the first that is not there: 0.
fn written_page(page: f64) -> i64 {
    if page.is_finite() && page.fract() == 0.0 && page.abs() <= MOST_EXACT {
        // A whole number the double holds exactly: the cast loses nothing.
        #[allow(clippy::cast_possible_truncation)]
        return page as i64;
    }
    0
}

#[cfg(test)]
mod tests;
