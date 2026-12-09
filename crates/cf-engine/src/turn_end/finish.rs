//! Finish: the chief (`cf task finish T-n`, the API's `POST /api/tasks/<n>/finish`) or the
//! human (Finish in the task's drawer) takes what the worker of a working task said last
//! as its result (the owner's decision of 2026-10-18: the chief can finish any working task).
//! A paused task is finished the same way, whichever pause it is in (the chief's explicit
//! call): the window's last complete answer since the latest message pasted into it. After a
//! tell that is the answer its turn on the tell ended with, which the chief is told (`paused`);
//! a pause that is none of a tell's (`cf task pause`, a Close, a stall) has whatever complete
//! answer the window wrote since its last message, if it wrote one, and a harness that marks the
//! text of a turn it was stopped in complete would give the chief those cut words (Claude Code
//! marks it incomplete). While a tell to the window is queued or being pasted Finish is refused:
//! the record holds the turn from before the tell, which is not its answer.
//!
//! A waiting task is finished the same way (T-1119): its window asked a question and ended its
//! turn, and the words it ended on are the result. The way out of a question that ConsensFlow
//! raised from a turn's last words (`turn_end::asks`) that were the result after all; the
//! question is withdrawn with the move, and `cf answer` no longer reaches it
//! (`cf-ledger`'s `withdraw_open_questions`). The chief's word is over the reader's here as
//! everywhere in Finish.
//!
//! The words of the turns that ended with a question of the worker's own out come first in what it
//! takes, as in a result the worker's turn end records (`earlier_turns`, T-1204): a Finish after the
//! answer went in gives the write-up the turn ended with before it, and the reply to the answer.
//!
//! It is the way out of a wait that has no end, and of a reader that reads a turn at work
//! that is not (T-442, dip-agentos's T-20): a job that runs for ever (a dev server, a
//! headless browser the harness moved to the background) never wakes its agent, and its
//! task stays working for as long as it runs; waiting is the default, and work has no time
//! limit. A monitor that said it ended (its time ran out, it was stopped, its socket
//! closed) is counted until what runs in its window says so: a monitor of a command is
//! over once a look finds no command of the harness's running in the window
//! (`super::Dispatcher::watch_monitors`); one of a socket or an MCP server, and every one
//! where the host cannot tell the window's commands (a harness that keeps its servers
//! otherwise, a tree it cannot read), by
//! Finish alone, for a real notice ends it in Claude Code, which says no status of it
//! after and refuses its TaskStop (`cf_harness::claude::record::jobs`). So it is for
//! **any working task**, held or not,
//! at rest or not: the chief's word overrides what the reader thinks. It takes the last
//! complete answer the worker wrote after the task's latest message pasted into its window
//! (`answers_to_the_task`'s `complete_run`: where it wrote no words after its last tool
//! call, the last it wrote before it, T-262), records it once as the result, with a line of
//! what it knows still runs, and ends nothing. It is refused, with the reason, where there is no such answer, where
//! the task is neither working nor paused, and where no member's open window works on it;
//! cancel is the way out then.
//!
//! **Finishing ends nothing.** The host cannot prove a process a job's: what still runs
//! goes on, and the window's close ends what the host can tell is the window's, as a
//! close does. A window the human keeps open keeps it; no other task goes into that window
//! (`ownership`).
//!
//! It is done at once, holding the window as a step does, so that no pass looks at the
//! window meanwhile: the answer is the task as it is with its result, or the refusal. A
//! second request finds the task done and is refused; a turn that ends later answers no
//! working task.

use std::rc::Rc;

use cf_base::refusal::Refusal;
use cf_ledger::{MessageView, NewNote, ParticipantView, TaskThread, TaskView};

use super::earlier_turns::with_earlier;
use super::{
    first_on_its_way, has_words, leftovers, lost_in_turn, pending_after_look, watching_of,
    with_leftovers, with_lost, words_of,
};
use crate::dispatcher::Dispatcher;
use crate::image_facts::for_task;
use crate::record::Record;
use crate::role_change::answers_to_the_task;
use crate::runtime::returning;
use crate::seams::EngineError;

/// A refusal of a task's move, as the ledger's are: its state, 409.
fn refused(code: &'static str, message: String) -> EngineError {
    EngineError::Refused(Refusal::with_status(code, message, 409))
}

/// A task finished, as it is now: done, with its result; and how many background jobs and
/// agents the worker's harness counted still running, none of which finishing ends.
#[derive(Debug, Clone, PartialEq)]
pub struct Finished {
    pub task: TaskView,
    pub jobs: usize,
    pub agents: usize,
    /// The words told to its window at work that waited for it and were withdrawn.
    pub withdrawn: Vec<MessageView>,
}

impl Dispatcher {
    /// `by` (the chief's handle, or the human's) finishes T-`number` of `project`: what its
    /// worker said last is its result (see above). Refused for a task that is neither working
    /// nor paused, that no member's open window works on, whose worker wrote no complete answer
    /// after its latest message, or whose window has words told to it on their way.
    pub async fn finish_task(
        self: &Rc<Self>,
        project: i64,
        number: i64,
        by: &str,
    ) -> Result<Finished, EngineError> {
        let (_, _, record) = self.finishable(project, number)?;
        let (this, held, by) = (Rc::clone(self), Rc::clone(&record), by.to_owned());
        let work = async move { this.finish_held(project, number, &by, &held).await };
        self.exclusive(&record, work).await.await
    }

    /// The task, its worker and the record of the window that works on it, where it is one
    /// to finish: working, waiting or paused, a member's, its window open.
    fn finishable(
        &self,
        project: i64,
        number: i64,
    ) -> Result<(TaskThread, ParticipantView, Rc<Record>), EngineError> {
        let found = self.seams.ledger.borrow().task(project, number)?;
        let Some(thread) = found else {
            return Err(EngineError::said(
                "unknown-task",
                format!("no task T-{number} in this project"),
            ));
        };
        if !matches!(thread.task.state.as_str(), "working" | "waiting" | "paused") {
            return Err(refused(
                "invalid-transition",
                format!("cannot finish T-{number}: it is {}", thread.task.state),
            ));
        }
        let worker = self
            .known_project(project)?
            .participants
            .into_iter()
            .find(|participant| {
                participant.seat().is_member()
                    && Some(&participant.handle) == thread.task.assignee.as_ref()
            });
        let Some(worker) = worker else {
            return Err(refused(
                "not-a-session",
                format!("cannot finish T-{number}: no member's window works on it"),
            ));
        };
        let record = self
            .record(worker.id)
            .filter(|record| record.window.borrow().pane.is_some());
        let Some(record) = record else {
            return Err(refused(
                "no-window",
                format!(
                    "cannot finish T-{number}: @{}'s window is not open, so nothing it said can be read; cancel it instead",
                    worker.handle
                ),
            ));
        };
        Ok((thread, worker, record))
    }

    /// The finish, holding the window: the task asked again (it may have moved while the
    /// step before held it), the window read now, and the result recorded.
    async fn finish_held(
        self: &Rc<Self>,
        project: i64,
        number: i64,
        by: &str,
        record: &Rc<Record>,
    ) -> Result<Finished, EngineError> {
        let (thread, participant, _) = self.finishable(project, number)?;
        // The record holds the turn from before a tell until the tell is pasted into the
        // window: what it says last then is not the answer to the tell (Calliope's P3 on
        // round 2).
        if self
            .seams
            .ledger
            .borrow()
            .tell_on_its_way(participant.id, thread.task.id)?
        {
            return Err(refused(
                "tell-on-its-way",
                format!(
                    "cannot finish T-{number}: the words you told @{} are on their way to its window, and its answer to them comes first; finish it once it has answered them, or cancel it",
                    participant.handle
                ),
            ));
        }
        let observed = returning(self.observe(&participant, record))
            .await
            .map_err(|why| {
                refused(
                    "unread",
                    format!(
                        "cannot finish T-{number}: @{}'s window could not be read: {why}",
                        participant.handle
                    ),
                )
            })?;
        // The task may have moved while the window was read.
        let (thread, _, _) = self.finishable(project, number)?;
        if first_on_its_way(record) {
            return Err(refused(
                "first-message-on-its-way",
                format!(
                    "cannot finish T-{number}: @{}'s window has not shown its first message yet, and its answer to it is the result; finish it once it has answered it, or cancel it",
                    participant.handle
                ),
            ));
        }
        // The turns a question of fact began are its asker's, never the task's result.
        let observed = self.without_facts(&participant, &observed)?;
        let items = observed.items();
        let replacements = self.seams.ledger.borrow().role_notes_to(participant.id)?;
        let start = self
            .latest_message_at(&thread, &participant, items, &replacements)?
            .ok_or_else(|| {
                refused(
                    "no-delivery",
                    format!(
                        "cannot finish T-{number}: no answer can be told to follow its latest message to @{}: the message is not in its window yet, or its record holds no paste of it; wait, send it a message about the task, or cancel it",
                        participant.handle
                    ),
                )
            })?;
        // Where torn-line counts the lines its record lost from (`lost_in_turn`): the paste of
        // the latest message about the task, before any later one (3.0.6-alpha.3's integration B).
        let delivered = self.delivered_at(participant.id, &thread, items)?;
        let lost = lost_in_turn(record, &observed, delivered);
        // A line lost in the turn may have been the answer: the refusal says so (Calliope's
        // P3 (a), T-624).
        let none = || {
            let handle = &participant.handle;
            let because = match lost {
                Some(line) => format!(
                    "; a line of @{handle}'s record was lost (record {line}) in the turn, which may have been its answer: send it a message about the task, or cancel it"
                ),
                None => "; wait for one, or cancel it".to_owned(),
            };
            refused(
                "no-answer",
                format!(
                    "cannot finish T-{number}: @{handle} has written no complete answer since its latest message about it{because}"
                ),
            )
        };
        let run = answers_to_the_task(&items[start + 1..], &replacements)
            .and_then(|answers| answers.complete_run)
            .ok_or_else(none)?;
        // A turn of tool calls alone wrote nothing: its placeholder is no result, and closes no
        // question of the task (CLN-60). The task and its questions stay as they are.
        if !has_words(&run) {
            return Err(refused(
                "no-words",
                format!(
                    "cannot finish T-{number}: @{} ended its last turn without writing anything, so there is no result to take; tell its window what to write (cf tell T-{number} \"…\"), or cancel it",
                    participant.handle
                ),
            ));
        }
        // Notes to the window about the task that have not reached it yet (told words, or
        // ConsensFlow's own) go in when it is next at rest, and the answer to them is the
        // result: finishing now would take an answer that came before them (Calliope's L1
        // on the merge with field-306, T-370; Devin arrival gap 4).
        // Not the words told while it was at work (`cf tell`): Finish takes the result as it
        // stands and withdraws them, and says so.
        let told =
            self.seams
                .ledger
                .borrow()
                .notes_waiting_for_finish(project, number, participant.id)?;
        if told {
            return Err(refused(
                "words-on-their-way",
                format!(
                    "cannot finish T-{number}: words for @{} are on their way to its window, and its answer to them is the result; finish it once it has answered them, or cancel it",
                    participant.handle
                ),
            ));
        }
        // What the turn left, as the note to the chief counts it: a monitor that said it ended
        // is over where a look found no command in the window.
        let pending = pending_after_look(&observed, watching_of(&record.held.borrow()));
        // The turns that ended with a question of the worker's out come first, as in a
        // result the worker's own turn end records (T-1204).
        let earlier =
            self.earlier_turns(&thread, &participant, items, &replacements, &words_of(&run))?;
        let words = for_task(
            &thread.task,
            with_earlier(
                with_lost(words_of(&run), &participant.handle, lost),
                &earlier,
            ),
        );
        let body = with_leftovers(
            words,
            &leftovers(&participant.handle, pending, Some(by), observed.settled),
        );
        // The stop the task was asked of its window, owed still, is settled by the finish:
        // the task leaves the window's hands here, whatever look comes before a reopen.
        let owed = self
            .seams
            .ledger
            .borrow()
            .stop_of(participant.id)?
            .filter(|stop| stop.task_id == thread.task.id);
        // Checked again in the write: the person's own finish passes, a window must be the
        // task's decider still (a removal can land while the pane was being looked at).
        let moved = self.seams.ledger.borrow_mut().record_finished_by(
            project,
            number,
            by,
            &body,
            (pending.jobs, pending.agents),
        )?;
        // The words withdrawn are told to whoever told them but the one who finished (its own
        // reply names them): once, in a note about the task. The chief whose tell went with the
        // person's Finish reads the result knowing its words were not read.
        self.tell_the_withdrawn(project, number, by, &moved.withdrawn)?;
        self.settle_at_departure(record, owed.as_ref());
        record.held.borrow_mut().reset();
        self.changed();
        Ok(Finished {
            task: moved.task,
            jobs: pending.jobs,
            agents: pending.agents,
            withdrawn: moved.withdrawn,
        })
    }

    /// Tells each who told the `withdrawn` words, but `by` (who finished the task, and whose
    /// reply says which), that its Finish withdrew them: a note about the task, once.
    fn tell_the_withdrawn(
        &self,
        project: i64,
        number: i64,
        by: &str,
        withdrawn: &[MessageView],
    ) -> Result<(), EngineError> {
        let mut senders: Vec<&str> = Vec::new();
        for sender in withdrawn.iter().filter_map(|told| told.sender.as_deref()) {
            if sender != by && !senders.contains(&sender) {
                senders.push(sender);
            }
        }
        for sender in senders {
            let ids: Vec<String> = withdrawn
                .iter()
                .filter(|told| told.sender.as_deref() == Some(sender))
                .map(|told| format!("m-{}", told.id))
                .collect();
            let (what, verb, them) = match ids.as_slice() {
                [one] => (one.clone(), "is", "it"),
                several => (several.join(", "), "are", "them"),
            };
            self.seams.ledger.borrow_mut().note(
                project,
                &NewNote {
                    from: None,
                    to: sender.to_owned(),
                    body: format!(
                        "@{by} finished T-{number}. What you told its window, {what}, had not gone in and {verb} withdrawn: the result is what it said before {them}."
                    ),
                    task: Some(number),
                },
            )?;
        }
        Ok(())
    }
}
