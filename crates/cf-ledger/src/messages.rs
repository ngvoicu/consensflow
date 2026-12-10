//! Messages: notes, questions and their answers, delivered into a window one at
//! a time and oldest first, except the human's, which wait in the app until
//! read (`delivery`), or taken back out of a window that had them
//! (`taken_back`); what a window keeps, which rides in the paste of the
//! words that send it on (`carrying`); what makes a message received, and what
//! that does to its task (`receipt`); the human's gate, which holds one agent's
//! word to another until the human passes it on or declines it (`gate`); the
//! one asked, told to answer again when an answer did not stand (`again`); and
//! the note that tells a requester its tasks stalled, one for the tasks of a
//! pass, which goes when they are resumed (`pauses`); the note that gives it the
//! last complete answer of a paused task's window, which a resume does not take
//! back (`paused_answers`); the note that tells
//! it a task is held for its member's quota, and that it goes on (`holds`); the
//! note that says a conversation its role again, which the ledger knows for one
//! (`roles`); and the words told to a task's window before the window has it,
//! kept for it (`told`).

mod again;
mod carrying;
mod continuations;
mod delivery;
pub(crate) mod gate;
mod holds;
mod mail;
mod paused_answers;
mod pauses;
mod receipt;
mod roles;
mod taken_back;
mod told;

use cf_proto::ledger::{MessageView, Question};
use cf_proto::seat::Seat;
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};

use crate::holding::Bound;
use crate::model::{self, require_active, LedgerError, FINISHED_TASK_STATES, MAX_BODY};
use crate::questions::{render_choices, render_questions, require_choices, require_questions};
use crate::queue::{queue, send, withdraw, Queued, Sent};
use crate::store::Store;
use crate::tasks::{pause_task_naming, paused_by_consensflow, take_over_pause};
use crate::views::{message_view, TaskRow, MESSAGE_SELECT};

/// The durable withdrawal reason of a question whose task left its window.
pub const MOVED_QUESTION: &str = "the task moved to another window";
pub(crate) const RESTARTED_QUESTION: &str = "ConsensFlow restarted";
pub(crate) const CLOSED_PROJECT_QUESTION: &str = "the project closed";

pub(crate) use again::tell_sent_back;
pub(crate) use carrying::{
    adopt, fold, reconcile_released, release_carried, release_stranded, transfer,
};
pub use continuations::{
    continuation, continuation_in, continuation_tasks, cut_turn, cut_turn_unquoted,
};
pub(crate) use continuations::{withdraw_continuations, withdraw_stale};
pub(crate) use continuations::{withdraw_each, withdraw_queued_note};
#[cfg(feature = "test-support")]
pub(crate) use delivery::forget_receipt;
pub use delivery::GivenUp;
pub(crate) use delivery::{
    admit, begin_delivery, cancel_message, confirm_delivery, confirm_delivery_telling,
    confirm_sent_by_hand, confirm_unproven, delivery_begun_at, delivery_begun_ms, fail_delivery,
    first_received, give_up_delivery, given_back_because, hand_over_ended, handed_once,
    handed_over, handed_over_condition, handed_to_nobody, handed_unshown, in_flight, last_given,
    last_pasted, last_pastes, next_delivery, next_delivery_of, note_handed_once, note_since,
    owed_unless_read, paste_into, pasted_into, received_of, retry_delivery, with_work,
};
pub use delivery::{HandOver, Owed, WITHDRAWN_AFTER_HANDED};
pub(crate) use gate::{approve_message, decline_message, mark_read, withdraw_held_landings, Which};
pub use holds::is_busy_note;
pub(crate) use holds::{
    note_bound_hold, note_hold, note_hold_busy, note_hold_moved, note_hold_unavailable,
    said as hold_said, tell_goes_on,
};
pub(crate) use mail::{
    address_of, ask_fact, ask_named, cancel_stale_facts, fact_of, facts_to, had_a_lead, note_named,
};
pub use mail::{fact_closed_words, Address, FACT};

/// A context-bound task's hold and the configured backup the requester can consider.
pub struct BoundHoldNote<'a> {
    pub to: &'a str,
    pub number: i64,
    pub handle: &'a str,
    pub backup: &'a str,
    /// The reset for quota, or none for an account refusal.
    pub until: Option<&'a str>,
    pub form: Option<cf_proto::hold::HoldForm>,
}

/// Explain the choice to restart context-bound work, without promising which member takes it.
pub fn bound_backup_guidance(number: i64, backup: &str) -> String {
    format!("Its configured backup is @{backup} (see cf staff for availability). This task stays with its original conversation. To use a fresh window, use cf task cancel T-{number} and cf task add for the role and tier; supply the needed context, which will not follow the new task, and inspect and reconnect its dependants.")
}
pub(crate) use paused_answers::{
    answer_to_current_pause, given as paused_answer_given, note as note_paused_answer,
    put_back as put_back_paused_answers, queued as queued_paused_answers,
    recover_after_lost_answer, tell_on_its_way, tell_pause_ways_on,
    withdraw as withdraw_paused_answers,
};
pub(crate) use pauses::{
    join_pause_note, leave_pause_notes, note_held_for_context, note_pause, note_stall, say_again,
    warnings_on_their_way, warnings_queued, Afterwards,
};
pub use pauses::{MAY_STILL_RUN, NOT_PROVEN_GONE};
pub(crate) use receipt::{
    claim_answer, door_born_closed, hold_for_receipt, open_questions, outstanding,
    questions_to_report, receive_read, receive_read_part, reconcile, reconcile_answered_on_open,
    release_all_claims, release_claims, settle_claim,
};
pub use receipt::{Read, ReceiptHold, TURN_ON_OPEN_QUESTION};
pub(crate) use roles::{note_role, role_notes_to, role_of_note};
pub(crate) use taken_back::take_back;
pub(crate) use told::{
    drop_queued_but_told, kept_through_leaving, launch_called_off, notes_waiting,
    notes_waiting_for_finish, sent_at_work_of, tell_queued, told_unreceived, withdraw_at_work,
    Dropped,
};
pub use told::{is_told, sent_at_work, told_at_work, waiting_for_the_reopen};

/// A note: from a participant (ConsensFlow itself when none) to another,
/// about one of the project's tasks or none.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NewNote {
    pub from: Option<String>,
    pub to: String,
    pub body: String,
    pub task: Option<i64>,
}

/// A note of ConsensFlow's own that asks its reader no decision: to a chief it is shown,
/// not typed (`queue`'s [`crate::queue::SHOWN`]), `aside` its words on the task's line;
/// to anyone else it is queued as [`note`] queues one.
pub(crate) fn show(
    store: &mut Store,
    project_id: i64,
    note: &NewNote,
    aside: &str,
) -> Result<MessageView, LedgerError> {
    send(
        store,
        project_id,
        &Sent {
            from: note.from.as_deref(),
            to: &note.to,
            body: &note.body,
            task: note.task,
            kind: "note",
            shown: Some(aside),
            ..Sent::default()
        },
    )
}

/// A question for a coordinator: who asks it and whom, about which task,
/// and what it asks, in words or as a harness's question tool asked it, with
/// options; an urgent one is the chief's `cf tell` to a task's window.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NewQuestion {
    pub from: Option<String>,
    pub to: String,
    pub body: Option<String>,
    pub task: Option<i64>,
    pub questions: Option<Value>,
    pub urgent: bool,
}

pub(crate) fn note(
    store: &mut Store,
    project_id: i64,
    note: &NewNote,
) -> Result<MessageView, LedgerError> {
    send(
        store,
        project_id,
        &Sent {
            from: note.from.as_deref(),
            to: &note.to,
            body: &note.body,
            task: note.task,
            kind: "note",
            ..Sent::default()
        },
    )
}

/// A note of ConsensFlow's own, on no task, to participant `to` by its id ([`note`] to it).
pub(crate) fn seat_note(
    store: &mut Store,
    project_id: i64,
    to: i64,
    body: &str,
) -> Result<MessageView, LedgerError> {
    if store.participant_row(to)?.project_id != project_id {
        return Err(LedgerError::refused_with(
            "unknown-participant",
            format!("no participant {to} in project {project_id}"),
            404,
        ));
    }
    send(
        store,
        project_id,
        &Sent {
            to_id: Some(to),
            body,
            kind: "note",
            ..Sent::default()
        },
    )
}

/// A note that reports the ended turn `turn` of a window to its task's requester (T-2197):
/// as [`note`], and its `message.sent` event carries `report: turn`, which is how the ledger
/// knows the turn was told (`questions_to_report`).
pub(crate) fn report_note(
    store: &mut Store,
    project_id: i64,
    note: &NewNote,
    turn: &str,
) -> Result<MessageView, LedgerError> {
    send(
        store,
        project_id,
        &Sent {
            from: note.from.as_deref(),
            to: &note.to,
            body: &note.body,
            task: note.task,
            kind: "note",
            report: Some(turn),
            ..Sent::default()
        },
    )
}

/// A question for a coordinator; the asker's task waits for the answer. The
/// human is never asked on the board: the chief asks them in its own
/// terminal, where they work with it. With questions, the question carries
/// options as a harness's own question tool asked them, and its text is
/// rendered from them. An urgent question is the chief's `cf tell` to a
/// task's window: the task is paused for it, and the question says so.
pub(crate) fn ask(
    store: &mut Store,
    project_id: i64,
    question: &NewQuestion,
) -> Result<MessageView, LedgerError> {
    Ok(ask_naming(store, project_id, question)?.0)
}

/// [`ask`], and with the question the told notes its pause cancelled (an urgent question
/// pauses its task, and the pause takes back what the chief wrote for the window).
pub(crate) fn ask_naming(
    store: &mut Store,
    project_id: i64,
    question: &NewQuestion,
) -> Result<(MessageView, Vec<MessageView>), LedgerError> {
    ask_placed(
        store,
        project_id,
        question,
        &QuestionTo::Named(question.to.clone()),
        None,
    )
}

/// Whom a question is put to: the decider of the task it is bound to (a member's own question,
/// by `cf ask`, its harness's question tool or last words that ask), or the participant named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuestionTo {
    /// The decider of the task the question is bound to; bound to none, the chief.
    TaskGiver,
    /// The participant of this handle.
    Named(String),
}

/// [`ask_naming`] put to `to`. `bound` is the holding a window's question was resolved to
/// before it reached here; None resolves a member's to its window's holding now. The binding,
/// the recipient (and with it the gate and the reminder) are made from that one holding.
pub(crate) fn ask_placed(
    store: &mut Store,
    project_id: i64,
    question: &NewQuestion,
    to: &QuestionTo,
    bound: Option<Bound>,
) -> Result<(MessageView, Vec<MessageView>), LedgerError> {
    let Some(from) = question.from.as_deref() else {
        return Err(LedgerError::refused(
            "unknown-participant",
            "a question names who asks it",
        ));
    };
    let options = question
        .questions
        .as_ref()
        .map(require_questions)
        .transpose()?;
    store.write(|store| {
        // A member's own question is bound first; its recipient is that holding's decider.
        let mut bound = bound;
        // A member's own question whose decider is the human (a project with no chief: the
        // human's task, or none) is put to the person, who answers it from the page; every
        // other way to the human (named, urgent, a coordinator's) is the terminal's.
        let mut to_the_person = false;
        let recipient = match to {
            QuestionTo::Named(handle) => handle.clone(),
            QuestionTo::TaskGiver => {
                debug_assert!(
                    question.to.is_empty(),
                    "a question put to its task's giver names no recipient: `to` is read by nothing"
                );
                let asker = store.participant_by_handle(project_id, from)?;
                let held = if !question.urgent && asker.seat().is_member() {
                    let held = match bound {
                        Some(held) => held,
                        None => crate::holding::bound_now(store, asker.id)?,
                    };
                    bound = Some(held);
                    held.task()
                } else {
                    None
                };
                to_the_person = !question.urgent && asker.seat().is_member();
                crate::actor::question_recipient(store, project_id, held)?
            }
        };
        let question_to = recipient.as_str();
        if store.participant_by_handle(project_id, question_to)?.seat() == Seat::Human
            && !to_the_person
        {
            let lead = match store.participant_by_handle(project_id, from) {
                Ok(asker) => asker.seat().coordinates() && !asker.seat().is_chief(),
                Err(refused) if refused.code().is_some() => false,
                Err(failed) => return Err(failed),
            };
            return Err(LedgerError::refused_with(
                "ask-in-your-terminal",
                if lead {
                    "the human is asked in your terminal, not on the board"
                } else {
                    "the human is asked in the chief's terminal, not on the board"
                },
                403,
            ));
        }
        // The pause first, as one step with the tell: what it withdraws from
        // the window is never the tell, and a tell refused below pauses nothing.
        let mut withdrawn = Vec::new();
        if question.urgent {
            let Some(number) = question.task else {
                return Err(LedgerError::refused_with(
                    "unknown-task",
                    format!("no task T-undefined in project {project_id}"),
                    404,
                ));
            };
            // A task paused already is paused for the tell all the same: one its
            // project's suspension paused is the teller's from now on.
            // A task ConsensFlow paused on its own (held, stalled) is the teller's now: its
            // stop is asked, and it goes on only by a resume (T-1220's P1-1).
            let task = store.task_row(project_id, number)?;
            // Who may pause it is asked before its state is: a task paused already is taken
            // over below, and only by one that may pause it.
            let asker = store.participant_by_handle(project_id, from)?;
            crate::actor::require_pauser(store, &task, Some(&asker))?;
            if task.state == "paused" && !paused_by_consensflow(store, &task)? {
                take_over_pause(store, &task, from)?;
            } else {
                withdrawn = pause_task_naming(store, project_id, number, Some(from), None)?.1;
            }
        }
        let body = match &options {
            Some(options) => render_questions(options),
            None => question.body.clone().unwrap_or_default(),
        };
        // The window that asks about its task, and the task as it is now.
        let asking = match question.task {
            Some(number) => {
                let row = store.task_row(project_id, number)?;
                let asker = store.participant_by_handle(project_id, from)?;
                // The named task may be the topic of a question from a later
                // holding. Only the last delivered holding decides where its
                // answer goes, including when the topic is an earlier task.
                let holding = crate::holding::of(store, asker.id)?;
                let other_holding = match holding {
                    Some(h) if h.active && h.task_id != row.id => crate::holding::matches(
                        store,
                        asker.id,
                        Some(h.task_id),
                        Some(h.first_brief),
                    )?
                    .then_some(h),
                    _ => None,
                };
                if !question.urgent && other_holding.is_none() {
                    if let Some(held) = holding.filter(|h| h.task_id == row.id) {
                        if !crate::holding::matches(
                            store,
                            asker.id,
                            Some(held.task_id),
                            Some(held.first_brief),
                        )? {
                            if row.assignee_id == Some(asker.id)
                                && matches!(row.state.as_str(), "accepted" | "cancelled" | "failed")
                            {
                                return Err(LedgerError::refused_with(
                                    "task-ended",
                                    format!(
                                        "T-{number} is {}: this window cannot ask on it now",
                                        row.state
                                    ),
                                    409,
                                ));
                            }
                            return Err(LedgerError::refused_with(
                                "question-moved",
                                format!(
                                    "T-{number} {}: this window cannot ask on it now",
                                    moved_task_location(store, &row)?
                                ),
                                409,
                            ));
                        }
                    }
                }
                if let Some(holding) = other_holding.filter(|_| !question.urgent) {
                    Some(store.task_row(project_id, holding.task_number)?)
                } else {
                    (row.assignee_id == Some(asker.id) && !question.urgent).then_some(row)
                }
            }
            None => None,
        };
        let shut = match &asking {
            Some(row) => door_born_closed(store, row)?,
            None => false,
        };
        let message = send(
            store,
            project_id,
            &Sent {
                from: Some(from),
                to: question_to,
                body: &body,
                task: question.task,
                kind: "question",
                questions: options.as_deref(),
                urgent: question.urgent,
                door_closed: shut,
                ..Sent::default()
            },
        )?;
        if !question.urgent {
            let asker = store.participant_by_handle(project_id, from)?;
            if asker.seat().is_member() {
                let bound = match bound {
                    Some(bound) => bound,
                    None => crate::holding::bound_now(store, asker.id)?,
                };
                crate::holding::bind(store, message.id, asker.id, bound)?;
            }
        }
        if let Some(row) = asking {
            reconcile(store, row.id)?;
        }
        Ok((message, withdrawn))
    })
}

/// The answer goes back to whoever asked; the one asked answers. A plain
/// question's answer is delivered into the asker's window. A question with
/// options is answered by choice (or by text: one line per question of an ask
/// of several, any text for an ask of one, `require_choices`): its harness
/// door can claim and receive the answer. An answer on its way ends the task's
/// wait, but still reaches the window as before. A question on a task that is over (accepted, cancelled
/// or failed) takes no answer, from either side: nobody waits for it. A
/// question answered is never typed in after (`settle_answered`). `from` is the answerer's participant
/// id: handles repeat across projects (every chief is `chief`), ids never do.
pub(crate) fn answer(
    store: &mut Store,
    question_id: i64,
    from: i64,
    body: Option<&Value>,
    choices: Option<&Value>,
) -> Result<MessageView, LedgerError> {
    store.write(|store| {
        let question = store
            .message(question_id)?
            .filter(|question| question.kind == "question")
            .ok_or_else(|| {
                LedgerError::refused_with(
                    "not-a-question",
                    format!("message {question_id} is not a question"),
                    409,
                )
            })?;
        let answerer = store.participant_row(from)?;
        let by_the_person = answerer.seat() == Seat::Human;
        let (asker_id, mentioned_task): (Option<i64>, Option<i64>) = store.db.query_row(
            "SELECT sender_id, task_id FROM message WHERE id = ?",
            [question_id],
            |row| Ok((row.get("sender_id")?, row.get("task_id")?)),
        )?;
        let binding = crate::holding::binding_task(store, question_id)?;
        let task_id = binding.unwrap_or(mentioned_task);
        // The one asked, or (a question with options) the asker itself: its
        // window may have answered first, and the board's copy takes that answer.
        let from_window = !question.questions.is_null() && Some(answerer.id) == asker_id;
        // Who answers it now: the one it was put to, or whoever inherited it at a removal
        // ([`crate::handover::answerer_id`]). One that left is removed, for everyone: its
        // question passes to nobody a removal did not name.
        let holder = store.participant_row(crate::handover::answerer_id(store, &question)?)?;
        if answerer.id != holder.id && !from_window {
            if answerer.id == question.recipient_id
                || crate::handover::held_by(store, question_id, answerer.id)?
            {
                require_active(&answerer)?;
            }
            require_active(&holder)?;
            let put_to = holder.handle.clone();
            return Err(LedgerError::refused_with(
                "not-your-question",
                format!("the question was put to {put_to}, not {}", answerer.handle),
                403,
            ));
        }
        // A question its own task's result closed says what reaches the window now, before
        // the refusals about the window it was asked in.
        if question.state == "cancelled" {
            let task = match binding {
                Some(_) => crate::holding::task_of_question(store, question_id)?,
                None => message_task(store, question_id)?,
            };
            if let Some(task) = task
                .filter(|task| question.reason.as_deref() == Some(&gave_result_reason(task.number)))
            {
                return Err(closed_by_the_result(question_id, &task));
            }
        }
        if crate::holding::awaiting_handover(store, question_id)? {
            return Err(LedgerError::refused_with("handover-pending", "This window is receiving another brief. Wait for the send to finish, then try again.", 409));
        }
        if crate::holding::question_is_live(store, question_id)? == Some(false) {
            if let Some(task) = crate::holding::task_of_question(store, question_id)? {
                if FINISHED_TASK_STATES.contains(&task.state.as_str()) {
                    return Err(finished_task_takes_no_answer(store, &task, by_the_person)?);
                }
                return Err(moved_task_takes_no_answer(store, &task, by_the_person)?);
            }
            return Err(LedgerError::refused_with("question-window-closed", "the window that asked this question has ended; start a new task with what you meant to answer", 409));
        }
        let answer_task = match binding {
            Some(_) => crate::holding::task_of_question(store, question_id)?,
            None => message_task(store, question_id)?,
        };
        if let Some(task) = answer_task {
            // A question from before tracking that a move closed is refused as a tracked one.
            if question.reason.as_deref() == Some(MOVED_QUESTION)
                && (binding.is_some() || question.state == "cancelled")
            {
                return Err(moved_task_takes_no_answer(store, &task, by_the_person)?);
            }
            if FINISHED_TASK_STATES.contains(&task.state.as_str()) {
                return Err(if binding.is_some() {
                    finished_task_takes_no_answer(store, &task, by_the_person)?
                } else {
                    legacy_finished_task_takes_no_answer(&task)
                });
            }
        }
        if answered(store, question_id)? {
            return Err(LedgerError::refused_with(
                "already-answered",
                format!("m-{question_id} has its answer"),
                409,
            ));
        }
        // A question the ledger withdrew with no answer ever given (its task was finished
        // while it was open) is answered by no one: its words, if the chief took them, are the
        // result. One whose answer failed or was cancelled still obliges, and takes another.
        let finished_task = if binding.is_some() {
            crate::holding::task_of_question(store, question_id)?
        } else {
            None
        };
        let finished = finished_task.is_some_and(|task| {
            question.reason.as_deref() == Some(&format!("T-{} was finished", task.number))
        });
        if question.state == "cancelled" && (finished || !has_any_answer(store, question_id)?) {
            return Err(LedgerError::refused_with(
                "question-withdrawn",
                format!(
                    "m-{question_id} was withdrawn{}: nobody waits for this answer",
                    question
                        .reason
                        .as_deref()
                        .map_or_else(String::new, |reason| format!(" ({reason})"))
                ),
                409,
            ));
        }
        let asked: Option<Vec<Question>> = match &question.questions {
            Value::Null => None,
            questions => Some(serde_json::from_value(questions.clone())?),
        };
        let picks = asked
            .as_deref()
            .map(|asked| require_choices(asked, choices, body))
            .transpose()?;
        let text = match (&asked, &picks) {
            (Some(asked), Some(picks)) => render_choices(asked, picks),
            _ => body.and_then(Value::as_str).unwrap_or_default().to_string(),
        };
        model::require_text(&text, "body", MAX_BODY)?;
        require_active(&answerer)?;
        // A pause's asker may have been removed: its answer goes to who asks it now.
        let asker = if question.urgent && !by_the_person {
            crate::handover::asker_of(store, &question)?
        } else {
            store.participant_of(asker_id)?
        };
        require_active(&asker)?;
        let id = queue(
            store,
            question.project_id,
            &Queued {
                to: asker.id,
                from: Some(answerer.id),
                kind: "answer",
                task_id,
                reply_to: Some(question_id),
                body: &text,
                from_window,
                choices: picks.as_deref(),
                ..Queued::default()
            },
        )?;
        store.log(
            question.project_id,
            "message.sent",
            json!({ "message": id, "kind": "answer", "from": answerer.handle, "to": if asker_id == Some(asker.id) { question.sender.clone() } else { Some(asker.handle.clone()) } }),
        )?;
        // If the window's turn was observed first, its note may still be waiting
        // for the chief. The answer and the change of that note are one write.
        if let Some(task) = message_task(store, id)? {
            paused_answers::show_answered(store, &task, question_id, false)?;
        }
        // A question still gated is answered before the one asked saw it: it goes
        // no further. So is one still queued that the asker's own window answered.
        // One still queued that the one asked answered is theirs: they answered it.
        if question.state == "gated" || (question.state == "queued" && from_window) {
            withdraw(store, question_id, &format!("answered by @{}", answerer.handle))?;
        }
        settle_answered(store, question_id)?;
        crate::waiting_questions::end(store, question_id)?;
        let answer = known_message(store, id)?;
        // An answer on its way ends the wait; a gated one still waits for the human.
        if let Some(task_id) = task_id {
            reconcile(store, task_id)?;
        }
        Ok(answer)
    })
}

/// The task may have moved again since the question was withdrawn. Say where it is now,
/// not where it first went, and direct the answerer's words to the task itself.
fn moved_task_takes_no_answer(
    store: &Store,
    task: &TaskRow,
    for_the_person: bool,
) -> Result<LedgerError, LedgerError> {
    let number = task.number;
    let place = moved_task_location(store, task)?;
    let holder_gone = match task.assignee_id {
        Some(id) => {
            let holder = store.participant_row(id)?;
            holder.left_at.is_some()
                || holder.member_id.is_some_and(|member| {
                    store
                        .participant_row(member)
                        .is_ok_and(|p| p.left_at.is_some())
                })
        }
        None => false,
    };
    // The person answers on the page, where no `cf` runs: the board's own way on (leads step
    // 23a). A coordinator's words stay as they were.
    if for_the_person {
        let tell = if task.deleted_at.is_some() || holder_gone {
            "Start a new task with what you meant to answer."
        } else {
            match task.state.as_str() {
                "done" | "failed" | "accepted" | "cancelled" => {
                    "Start a new task with what you meant to answer."
                }
                "paused" => "Resume it on the board with what you meant to answer.",
                _ => "It is still running on the board: you can finish or cancel it there, and start a new task with what you meant to answer.",
            }
        };
        return Ok(LedgerError::refused_with(
            "question-moved",
            format!("T-{number} {place}. {tell}"),
            409,
        ));
    }
    let tell = if task.deleted_at.is_some() {
        "This task was deleted. Start a new task with what you meant to answer, or use cf tell on the new task.".to_owned()
    } else if holder_gone {
        "Its former window has ended. Start a new task with what you meant to answer.".to_owned()
    } else {
        match task.state.as_str() {
        "done" | "failed" => "Start a new task with what you meant to answer.".to_owned(),
        "accepted" | "cancelled" => "This task cannot receive a tell. Start a new task with what you meant to answer, or use cf tell on the new task.".to_owned(),
        _ => format!("Use cf tell T-{number} \"…\" for what you meant to answer."),
    }
    };
    Ok(LedgerError::refused_with(
        "question-moved",
        format!("T-{number} {place}. {tell}"),
        409,
    ))
}

/// The current location, shared with notices about undelivered answers.
pub(crate) fn moved_task_location(store: &Store, task: &TaskRow) -> Result<String, LedgerError> {
    Ok(if matches!(task.state.as_str(), "accepted" | "cancelled") {
        // The old assignee is still recorded, but no longer holds the task.
        format!("is {}", task.state)
    } else if let Some(window) = task.assignee_id {
        let window = store.participant_row(window)?;
        let member = match window.member_id {
            Some(id) => store.participant_row(id)?,
            None => window,
        };
        if let Some(owner) = member.backup_of {
            let owner = store.participant_row(owner)?;
            format!(
                "is {} with backup @{} of @{}",
                task.state, member.handle, owner.handle
            )
        } else {
            format!("is {} with @{}", task.state, member.handle)
        }
    } else {
        match task.pool.as_deref() {
            Some(pool) => {
                let name = crate::roles::pool_name(Some(pool), task.tier.as_deref());
                let tier = if task.tier.is_some() { " tier" } else { "" };
                format!("is {} for its {name}{tier}", task.state)
            }
            None => format!("is {} and has no member", task.state),
        }
    })
}

/// The refusal of an answer to a question on a task that is over (accepted,
/// cancelled or failed): nobody waits for it, and a failed task is the one that
/// can be gone on with, so it is told how.
fn finished_task_takes_no_answer(
    store: &Store,
    task: &TaskRow,
    for_the_person: bool,
) -> Result<LedgerError, LedgerError> {
    if task.deleted_at.is_some()
        || task
            .assignee_id
            .is_some_and(|id| store.participant_row(id).is_ok_and(|p| p.left_at.is_some()))
    {
        return moved_task_takes_no_answer(store, task, for_the_person);
    }
    let number = task.number;
    let (code, words) = match task.state.as_str() {
        "cancelled" => (
            "task-cancelled",
            format!("T-{number} is cancelled: nobody waits for this answer. Start a new task with what you meant to answer."),
        ),
        "accepted" => (
            "task-accepted",
            format!(
                "T-{number} is accepted, so nobody waits for this answer. Start a new task with what you meant to answer."
            ),
        ),
        _ => (
            "task-failed",
            format!(
                "T-{number} failed, so nobody waits for this answer. Start a new task with what you meant to answer."
            ),
        ),
    };
    Ok(LedgerError::refused_with(code, words, 409))
}

/// Why a question that its task's result closed was withdrawn (T-2197).
pub fn gave_result_reason(number: i64) -> String {
    format!("T-{number} gave its result with it unanswered")
}

/// The refusal of an answer to a question its task's result closed: what sends words to its
/// window as the task stands now.
fn closed_by_the_result(question: i64, task: &TaskRow) -> LedgerError {
    let number = task.number;
    let way = match task.state.as_str() {
        "done" => format!(
            "To send words to its window, reopen the task: `cf task reopen T-{number} \"…\"`."
        ),
        "accepted" => format!(
            "To send words to its window, add a follow-up: `cf task add --after T-{number} \"…\"`."
        ),
        "queued" | "working" | "waiting" | "paused" => {
            format!("To send words to its window: `cf tell T-{number} \"…\"`.")
        }
        _ => "Start a new task with what you meant to answer.".to_owned(),
    };
    LedgerError::refused_with(
        "question-withdrawn",
        format!("m-{question} is closed: T-{number} gave its result with it unanswered. {way}"),
        409,
    )
}

/// Closes the questions `ids` of the task its result closed (T-2197): withdrawn with why,
/// whatever tracked them, their doors shut and their holding closed, so no answer is taken
/// for any, whether the window stays open or not. An answer to one that waits at the gate for
/// the person is withdrawn with them, in the result's words: the person's approval passes
/// nothing on after the result said the question was closed, and its recipient never reads it
/// ([`withdrawn_at_the_gate`]).
pub(crate) fn close_by_the_result(
    store: &mut Store,
    task: &TaskRow,
    ids: &[i64],
) -> Result<(), LedgerError> {
    close_questions(store, task, ids, &gave_result_reason(task.number)).map(|_| ())
}

/// The questions of `task` from before questions were tracked (no binding of theirs) that a
/// window of the task asked (one its brief was sent to), still open: no answer on its way or
/// received. Oldest first. A question another window asked about the task is not its own.
/// None that `except` asked, where it is given.
pub(crate) fn untracked_open_questions(
    store: &Store,
    task_id: i64,
    except: Option<i64>,
) -> Result<Vec<i64>, LedgerError> {
    Ok(store
        .db
        .prepare(
            "SELECT q.id FROM message q
             WHERE q.task_id = ?1 AND q.kind = 'question' AND q.urgent = 0
               AND NOT EXISTS (SELECT 1 FROM question_binding b WHERE b.question_id = q.id)
               AND q.sender_id IS NOT ?2
               AND q.state IN ('queued', 'delivering', 'gated', 'delivered', 'read')
               AND EXISTS (SELECT 1 FROM message t WHERE t.task_id = q.task_id
                             AND t.recipient_id = q.sender_id AND t.kind = 'task')
               AND NOT EXISTS (SELECT 1 FROM message a WHERE a.reply_to = q.id AND a.kind = 'answer'
                                 AND a.state IN ('queued', 'delivering', 'delivered', 'read'))
             ORDER BY q.id",
        )?
        .query_map(params![task_id, except], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// A move of `task` to another window closes its questions from before tracking as it closes
/// a tracked one ([`MOVED_QUESTION`]): nobody answers the window that left. The answers to them
/// it withdrew from the gate, for the move's note to name.
pub(crate) fn close_untracked_on_move(
    store: &mut Store,
    task: &TaskRow,
) -> Result<Vec<i64>, LedgerError> {
    let ids = untracked_open_questions(store, task.id, None)?;
    close_questions(store, task, &ids, MOVED_QUESTION)
}

/// Withdraws the questions `ids` of `task` for `reason`, their doors shut and their holding
/// closed, and each answer to them still held at the gate with them (its event says so). The
/// answers withdrawn.
fn close_questions(
    store: &mut Store,
    task: &TaskRow,
    ids: &[i64],
    reason: &str,
) -> Result<Vec<i64>, LedgerError> {
    let mut withdrawn = Vec::new();
    for id in ids {
        let held: Vec<i64> = store
            .db
            .prepare(
                "SELECT id FROM message WHERE reply_to = ? AND kind = 'answer' AND state = 'gated'
                 ORDER BY id",
            )?
            .query_map([id], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for answer in held {
            store.db.execute(
                "UPDATE message SET state = 'cancelled', reason = ?1 WHERE id = ?2",
                params![reason, answer],
            )?;
            store.log(
                task.project_id,
                "message.cancelled",
                json!({ "message": answer, "reason": reason, "gated": true }),
            )?;
            withdrawn.push(answer);
        }
        store.db.execute(
            "UPDATE message SET state = 'cancelled', reason = ?1,
                 door_closed_at = COALESCE(door_closed_at, (SELECT updated_at FROM task WHERE id = ?2))
             WHERE id = ?3 AND kind = 'question'",
            params![reason, task.id, id],
        )?;
        store.db.execute(
            "UPDATE question_binding SET closed = 1 WHERE question_id = ? AND closed = 0",
            [id],
        )?;
    }
    Ok(withdrawn)
}

/// A question recorded before holding tracking keeps the earlier refusal.
fn legacy_finished_task_takes_no_answer(task: &TaskRow) -> LedgerError {
    let number = task.number;
    let (code, words) = match task.state.as_str() {
        "cancelled" => (
            "task-cancelled",
            format!("T-{number} is cancelled: nobody waits for this answer"),
        ),
        "accepted" => (
            "task-accepted",
            format!("T-{number} is accepted, so it is finished and nobody waits for this answer: to give what is still wanted, add a task for the same window with cf task add --after T-{number} \"…\""),
        ),
        _ => (
            "task-failed",
            format!("T-{number} failed, so nobody waits for this answer: reopen T-{number} to go on with it (cf task reopen T-{number} \"…\")"),
        ),
    };
    LedgerError::refused_with(code, words, 409)
}

/// The questions a task's window asked, still open, are withdrawn when the task is finished
/// while it waits for their answers (the chief's Finish):
/// nobody waits for them now. A question not yet given to the chief is never given, and one
/// the chief has can no longer be answered (`answer` refuses it). One with an answer that
/// stands is the answerer's, and an urgent one is the chief's tell, not the window's.
pub(crate) fn withdraw_open_questions(
    store: &Store,
    task: &TaskRow,
    why: &str,
) -> Result<(), LedgerError> {
    let Some(window) = task.assignee_id else {
        return Ok(());
    };
    if why == "was finished" {
        store.db.execute(
            &format!(
                "UPDATE message SET state = 'cancelled', reason = ?1
                 WHERE task_id = ?2 AND sender_id = ?3 AND kind = 'question' AND urgent = 0
                   AND id NOT IN (SELECT question_id FROM question_binding)
                   AND state IN ('queued', 'delivering', 'gated', 'delivered', 'read')
                   AND NOT {}",
                has_standing_answer("message")
            ),
            params![format!("T-{} {why}", task.number), task.id, window],
        )?;
    }
    store.db.execute(
        &format!(
            "UPDATE message SET state = 'cancelled', reason = ?1
              WHERE {} = ?2 AND sender_id = ?3 AND kind = 'question' AND urgent = 0
                AND id IN (SELECT question_id FROM question_binding)
                AND (state IN ('queued', 'delivering', 'gated', 'delivered', 'read', 'failed')
                     OR (state = 'cancelled' AND reason IS NOT ?4 AND reason IS NOT ?5 AND reason IS NOT ?6\n                     AND reason IS NOT ('T-' || (SELECT number FROM task WHERE id = ?2) || ' gave its result with it unanswered') AND EXISTS (
                         SELECT 1 FROM message a WHERE a.reply_to = message.id AND a.kind = 'answer')))
                AND NOT {}",
            crate::holding::task_for_question_sql("message"),
            has_standing_answer("message")
        ),
        params![format!("T-{} {why}", task.number), task.id, window, MOVED_QUESTION, RESTARTED_QUESTION, CLOSED_PROJECT_QUESTION],
    )?;
    Ok(())
}

/// Whether `reader` may read `message` whole, by ids, never by handles: a message of its
/// project that it was sent and that does not wait at the gate for it, or one it sent; a
/// question it inherited at a removal, an answer to such a question that is not at the gate,
/// and that question's close notice. A question of fact cancelled before it reached a window
/// is not its member's, nor is a message withdrawn from the gate (by a removal or a result) or
/// declined there, which the person never let go.
pub(crate) fn may_read(
    store: &Store,
    reader: &crate::views::ParticipantRow,
    message: &MessageView,
) -> Result<bool, LedgerError> {
    if message.project_id != reader.project_id {
        return Ok(false);
    }
    let sender: Option<i64> = store.db.query_row(
        "SELECT sender_id FROM message WHERE id = ?",
        [message.id],
        |row| row.get(0),
    )?;
    if message.recipient_id == reader.id && !passed_on(store, reader, message)? {
        // What it sent itself (a held landing) is its own still once withdrawn or declined.
        return Ok(message.state != "gated"
            && !(message.is_fact()
                && message.state == "cancelled"
                && message.delivered_at.is_none())
            && (sender == Some(reader.id) || !withdrawn_at_the_gate(store, message)?));
    }
    if sender == Some(reader.id) {
        return Ok(true);
    }
    // An inheritor reads while it holds the question: in the project, its last hop's.
    if message.state == "gated" || reader.left_at.is_some() {
        return Ok(false);
    }
    Ok(store
        .db
        .prepare(
            "SELECT 1 FROM inherited i WHERE i.to_id = ?2
               AND i.hop = (SELECT MAX(l.hop) FROM inherited l WHERE l.question_id = i.question_id)
               AND (i.question_id = ?1
                    OR i.question_id = (SELECT m.reply_to FROM message m
                                        WHERE m.id = ?1 AND m.kind = 'answer')
                    OR i.question_id IN (SELECT w.question_id FROM question_wait w
                                         WHERE w.note_id = ?1))",
        )?
        .exists(params![message.id, reader.id])?)
}

/// SQL that holds where the message called `m` (cancelled, never delivered) was withdrawn while
/// it waited at the gate: a removal or a result withdrew it and wrote so (`message.cancelled`
/// with `gated`), or the person declined it (`message.declined`). The person never let it go.
fn withdrawn_at_the_gate_sql(m: &str) -> String {
    format!(
        "EXISTS (SELECT 1 FROM event e WHERE e.project_id = {m}.project_id AND json_valid(e.data)
            AND json_extract(e.data, '$.message') = {m}.id
            AND ((e.kind = 'message.cancelled' AND json_extract(e.data, '$.gated') = 1)
                 OR e.kind = 'message.declined'))"
    )
}

/// Whether `message` was withdrawn while it waited at the gate ([`withdrawn_at_the_gate_sql`]).
fn withdrawn_at_the_gate(store: &Store, message: &MessageView) -> Result<bool, LedgerError> {
    if message.state != "cancelled" || message.delivered_at.is_some() {
        return Ok(false);
    }
    Ok(store
        .db
        .prepare(&format!(
            "SELECT 1 FROM message m WHERE m.id = ?1 AND {}",
            withdrawn_at_the_gate_sql("m")
        ))?
        .exists([message.id])?)
}

/// Whether `reader`, one that left, received `message` and its question was handed on since:
/// an inheritor reads only while it holds the question, also one a question was addressed to
/// again in place before it left in turn (its last hop is another's now).
fn passed_on(
    store: &Store,
    reader: &crate::views::ParticipantRow,
    message: &MessageView,
) -> Result<bool, LedgerError> {
    if reader.left_at.is_none() {
        return Ok(false);
    }
    Ok(store
        .db
        .prepare(
            "SELECT 1 FROM inherited i
             WHERE i.hop = (SELECT MAX(l.hop) FROM inherited l WHERE l.question_id = i.question_id)
               AND i.to_id != ?2
               AND (i.question_id = ?1
                    OR i.question_id = (SELECT m.reply_to FROM message m
                                        WHERE m.id = ?1 AND m.kind = 'answer')
                    OR i.question_id IN (SELECT w.question_id FROM question_wait w
                                         WHERE w.note_id = ?1))",
        )?
        .exists(params![message.id, reader.id])?)
}

/// SQL that says the question called `question` (a table alias) has an answer
/// that stands: one on its way, being delivered, delivered, read, or still held
/// at the gate. One that was cancelled (declined, withdrawn, taken back with its
/// task) or that failed to arrive is none: the question takes another. The one
/// rule by which a second answer is refused (`answered`), by which the
/// chief's handoff lists what it has yet to answer (`chief_open_work`), and by
/// which a question is never typed in once answered (`settle_answered`).
pub(crate) fn has_standing_answer(question: &str) -> String {
    format!("EXISTS ({})", standing_answers(question))
}

/// SQL that finds the ids of the answers that stand ([`has_standing_answer`])
/// to the question called `question`.
fn standing_answers(question: &str) -> String {
    format!(
        "SELECT a.id FROM message a WHERE a.reply_to = {question}.id AND a.kind = 'answer'
                   AND a.state NOT IN ('cancelled', 'failed')"
    )
}

/// Whether a question has any answer, whatever became of it.
fn has_any_answer(store: &Store, question_id: i64) -> Result<bool, LedgerError> {
    Ok(store
        .db
        .prepare("SELECT 1 FROM message WHERE reply_to = ? AND kind = 'answer'")?
        .exists([question_id])?)
}

/// Whether a question has an answer that stands ([`has_standing_answer`]).
fn answered(store: &Store, question_id: i64) -> Result<bool, LedgerError> {
    Ok(store
        .db
        .prepare(&format!(
            "SELECT 1 FROM message q WHERE q.id = ? AND {}",
            has_standing_answer("q")
        ))?
        .exists([question_id])?)
}

/// A question that has an answer standing ([`has_standing_answer`]) is never
/// typed into its recipient's window, however it was read (T-260): the one
/// asked answered it, so it has it. Still `queued`, it is `read`, its receipt
/// naming the answer, read when the answer was written, which is when the one
/// asked had it: answered as it waited, or put back in the queue by a paste that
/// was not proved after it was answered. Any other question, or one in any other
/// state, is left as it is.
///
/// - No event is logged of it: the row says it, its receipt `{"answered": id}`
///   and its `delivered_at`, the answer's `created_at`; the answer's own
///   `message.sent` is the event, as it is of a question withdrawn at the gate
///   by its answer, and the clock is not read again (which kept Node's
///   recordings of the answer in place).
/// - A question answered while its paste is in flight (`delivering`) is the
///   paste's: confirmed, it is `delivered`, typed in with its "Run in your
///   shell: cf answer m-…" line, and `cf answer` then refuses it
///   (`already-answered`). Retried, it is settled here.
pub(super) fn settle_answered(store: &mut Store, question_id: i64) -> Result<(), LedgerError> {
    let question = known_message(store, question_id)?;
    if question.kind != "question" || question.state != "queued" {
        return Ok(());
    }
    let answer: Option<(i64, String)> = store
        .db
        .query_row(
            &format!(
                "SELECT id, created_at FROM message WHERE id = (
                   SELECT ({} ORDER BY a.id LIMIT 1) FROM message q WHERE q.id = ?)",
                standing_answers("q")
            ),
            [question_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if let Some((answer, at)) = answer {
        store.db.execute(
            "UPDATE message SET state = 'read', delivered_at = ?, receipt = ? WHERE id = ?",
            params![at, json!({ "answered": answer }).to_string(), question_id],
        )?;
    }
    Ok(())
}

/// What is on its way to a participant (queued, or being delivered), oldest first.
pub(crate) fn pending(store: &Store, participant_id: i64) -> Result<Vec<MessageView>, LedgerError> {
    messages(
        store,
        &format!(
            "{MESSAGE_SELECT} WHERE m.recipient_id = ? AND m.state IN ('queued', 'delivering')
       ORDER BY m.id"
        ),
        params![participant_id],
    )
}

/// A participant's messages, newest first, at most `limit`, whole: what
/// reached it or is on its way, never what still waits for the human. `cf
/// inbox` lists them over the local API.
pub(crate) fn inbox(
    store: &Store,
    participant_id: i64,
    limit: i64,
) -> Result<Vec<MessageView>, LedgerError> {
    messages(
        store,
        &format!(
            "{MESSAGE_SELECT} WHERE m.recipient_id = ? AND m.state != 'gated' ORDER BY m.id DESC LIMIT ?"
        ),
        params![participant_id, limit],
    )
}

/// [`inbox`] less the reminders withheld from their recipient, the newest
/// `limit` of what is left: they are filtered before they are counted, so none of
/// them hides an older message.
pub(crate) fn readable_inbox(
    store: &Store,
    participant_id: i64,
    limit: usize,
) -> Result<Vec<MessageView>, LedgerError> {
    let ids: Vec<i64> = store
        .db
        .prepare(
            // Nor one withdrawn or declined while it waited at the gate: its recipient never
            // reads it ([`withdrawn_at_the_gate`]), in the list as in full (T-2655, 3), unless
            // it sent it to itself.
            &format!(
                "SELECT id FROM message m WHERE m.recipient_id = ? AND m.state != 'gated'
                   AND NOT (m.state = 'cancelled' AND m.delivered_at IS NULL
                            AND m.sender_id IS NOT m.recipient_id AND {})
                 ORDER BY m.id DESC",
                withdrawn_at_the_gate_sql("m")
            ),
        )?
        .query_map([participant_id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut shown = Vec::new();
    for id in ids {
        if shown.len() == limit {
            break;
        }
        if crate::waiting_questions::withheld(store, id)?.is_none() {
            shown.push(known_message(store, id)?);
        }
    }
    Ok(shown)
}

/// The newest note ConsensFlow itself left the participant (one with no sender) whose
/// body opens with `opening`; none where it left none.
pub(crate) fn newest_own_note(
    store: &Store,
    participant_id: i64,
    opening: &str,
) -> Result<Option<MessageView>, LedgerError> {
    let length = i64::try_from(opening.chars().count()).unwrap_or(i64::MAX);
    Ok(messages(
        store,
        &format!(
            "{MESSAGE_SELECT} WHERE m.recipient_id = ? AND m.sender_id IS NULL AND m.kind = 'note' \
             AND substr(m.body, 1, ?) = ? ORDER BY m.id DESC LIMIT 1"
        ),
        params![participant_id, length, opening],
    )?
    .pop())
}

/// The messages a `MESSAGE_SELECT` finds.
fn messages(
    store: &Store,
    sql: &str,
    values: impl rusqlite::Params,
) -> Result<Vec<MessageView>, LedgerError> {
    Ok(store
        .db
        .prepare(sql)?
        .query_map(values, message_view)?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

/// A message the operation has just found or made.
fn known_message(store: &Store, id: i64) -> Result<MessageView, LedgerError> {
    store.message(id)?.ok_or_else(|| {
        LedgerError::refused_with("unknown-message", format!("no message {id}"), 404)
    })
}

/// A message in `state`, or a refusal saying which state it is in.
pub(crate) fn require_message(
    store: &Store,
    id: i64,
    state: &str,
) -> Result<MessageView, LedgerError> {
    let message = known_message(store, id)?;
    if message.state != state {
        return Err(LedgerError::refused_with(
            "invalid-transition",
            format!("message {id} is {}, not {state}", message.state),
            409,
        ));
    }
    Ok(message)
}

/// The task a message is about, if any.
pub(crate) fn message_task(store: &Store, message_id: i64) -> Result<Option<TaskRow>, LedgerError> {
    Ok(store
        .db
        .query_row(
            "SELECT t.* FROM task t JOIN message m ON m.task_id = t.id WHERE m.id = ?",
            [message_id],
            TaskRow::read,
        )
        .optional()?)
}
