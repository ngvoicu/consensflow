//! The ledger's messages, their delivery and the human's gate, as its callers
//! hold them.

use cf_proto::cf_word::CfWord;
use cf_proto::panes::PasteReport;
use rusqlite::OptionalExtension;
use serde_json::Value;

use super::Ledger;
use crate::{
    messages, Begun, Claim, GivenUp, HandOver, LedgerError, MessageView, NewNote, NewQuestion,
    Owed, Read, ReceiptHold,
};

impl Ledger {
    /// A window's closed-question wait whose old conversation has not yet
    /// been bounded. Its previous token was revoked; the new window has not
    /// opened yet, so its inbox read cannot overtake the snapshot.
    pub fn question_waits_without_boundary(
        &self,
        project: i64,
        window: i64,
    ) -> Result<Vec<(i64, i64, String)>, LedgerError> {
        Ok(self
            .store
            .db
            .prepare(
                "SELECT DISTINCT b.participant_id,c.id,c.native_session FROM question_binding b
             JOIN task t ON t.id=b.task_id AND t.assignee_id=b.participant_id
             JOIN project p ON p.id=t.project_id
             JOIN conversation c ON c.participant_id=b.participant_id AND c.ended_at IS NULL
             WHERE p.id=?1 AND p.state='open' AND b.participant_id=?2 AND b.closed IN (2,3)
               AND b.wait_last_item IS NULL AND c.native_session IS NOT NULL
               AND t.state IN ('working','waiting')",
            )?
            .query_map(rusqlite::params![project, window], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Record the last native item of the old conversation, without its words.
    /// The write is conditional on the same open project and conversation:
    /// another Resume, a task move, or a new conversation cannot inherit it.
    pub fn set_question_wait_boundary(
        &mut self,
        project: i64,
        window: i64,
        conversation: i64,
        session: &str,
        last_item: &str,
    ) -> Result<(), LedgerError> {
        self.store.write(|store| {
            store.db.execute(
                "UPDATE question_binding SET wait_conversation_id=?3, wait_last_item=?5
                 WHERE participant_id=?2 AND closed IN (2,3) AND wait_last_item IS NULL
                   AND EXISTS (SELECT 1 FROM task t JOIN project p ON p.id=t.project_id
                     JOIN conversation c ON c.id=?3 AND c.participant_id=?2
                     WHERE t.id=question_binding.task_id AND t.assignee_id=?2 AND p.id=?1
                       AND p.state='open' AND c.ended_at IS NULL AND c.native_session=?4
                       AND t.state IN ('working','waiting'))",
                rusqlite::params![project, window, conversation, session, last_item],
            )?;
            Ok(())
        })
    }

    /// Each read that can answer a closed-question wait, paired with the exact
    /// old conversation boundary for that question. An unbounded or different
    /// conversation cannot prove a later answer.
    pub fn read_closed_question_waits(
        &self,
        window: i64,
        task: i64,
    ) -> Result<Vec<(i64, i64, String, MessageView)>, LedgerError> {
        let rows: Vec<(i64,i64,String,i64)> = self.store.db.prepare(
            "SELECT b.question_id,b.wait_conversation_id,b.wait_last_item,m.id
             FROM question_binding b JOIN task t ON t.id=b.task_id AND t.assignee_id=b.participant_id
             JOIN conversation c ON c.id=b.wait_conversation_id AND c.participant_id=b.participant_id AND c.ended_at IS NULL
             JOIN message m ON m.task_id=b.task_id AND m.recipient_id=b.participant_id
             WHERE b.participant_id=?1 AND b.task_id=?2 AND b.closed=3 AND b.wait_last_item IS NOT NULL
               AND m.id>b.question_id AND m.state='read' AND m.kind IN ('note','answer')
               AND json_extract(m.receipt, '$.read') IN ('inbox','task')
             ORDER BY m.id DESC,b.question_id"
        )?.query_map(rusqlite::params![window,task], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?.collect::<rusqlite::Result<_>>()?;
        let mut out = Vec::new();
        for (question, conversation, last, id) in rows {
            if let Some(message) = self.store.message(id)? {
                out.push((question, conversation, last, message));
            }
        }
        Ok(out)
    }

    /// The engine saw a complete answer after this read and this exact old
    /// record boundary. Release only the same question and current holding.
    pub fn release_read_question_wait(
        &mut self,
        window: i64,
        task: i64,
        question: i64,
        message: i64,
        conversation: i64,
        last_item: &str,
    ) -> Result<bool, LedgerError> {
        self.store.write(|store| {
            let changed = store.db.execute(
                "UPDATE question_binding SET closed=1 WHERE question_id=?3 AND participant_id=?1 AND task_id=?2
                   AND closed=3 AND question_id < ?4 AND wait_conversation_id=?5 AND wait_last_item=?6
                   AND EXISTS (SELECT 1 FROM message m JOIN task t ON t.id=m.task_id
                     JOIN conversation c ON c.id=?5 AND c.participant_id=?1 AND c.ended_at IS NULL
                     WHERE m.id=?4 AND m.recipient_id=?1 AND m.task_id=?2 AND t.assignee_id=?1
                       AND t.state IN ('working','waiting') AND m.state='read' AND m.kind IN ('note','answer')
                       AND json_extract(m.receipt, '$.read') IN ('inbox','task'))",
                rusqlite::params![window,task,question,message,conversation,last_item],
            )?;
            if changed > 0 { crate::messages::reconcile(store, task)?; }
            Ok(changed > 0)
        })
    }

    /// Start a new in-memory engine lifetime without changing stored messages.
    pub fn begin_question_engine(&mut self) {
        self.store.question_run = crate::holding::new_run();
    }

    /// End the prospectively recorded holdings whose physical windows were
    /// lost with the previous engine. Called after their in-flight pastes have
    /// been settled, not by ledger open or a schema migration.
    pub fn close_questions_of_ended_engine(&mut self) -> Result<(), LedgerError> {
        self.store.write(|store| {
            let questions: Vec<(i64, Option<i64>)> = store.db.prepare(
                "SELECT question_id, task_id FROM question_binding WHERE closed = 0 AND run_id <> ? ORDER BY question_id"
            )?.query_map([&store.question_run], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            for (question, task) in questions {
                let place = crate::holding::task_place(store, task)?;
                if task.is_some() {
                    crate::holding::close_project_question(store, question, &place, None, crate::holding::ProjectWindowEnd::Restart)?;
                } else {
                    crate::holding::close_question(store, question, &place)?;
                }
            }
            store.db.execute("UPDATE question_holding SET closed = 2 WHERE closed = 0 AND run_id <> ?", [&store.question_run])?;
            Ok(())
        })
    }

    /// Rebind only an ended window's own task to a window reopened on the
    /// same conversation. Old questions remain closed and keep their run.
    pub fn resume_question_holding(
        &mut self,
        window: i64,
        number: i64,
    ) -> Result<bool, LedgerError> {
        self.store.write(|store| {
            let Some(holding) = crate::holding::of(store, window)? else {
                let task: Option<i64> = store.db.query_row(
                    "SELECT t.id FROM task t JOIN participant p ON p.id = ?1 JOIN project project ON project.id = t.project_id
                     WHERE t.number = ?2 AND t.assignee_id = p.id AND p.project_id = t.project_id AND p.left_at IS NULL
                       AND t.deleted_at IS NULL AND project.state = 'open' AND t.state IN ('working', 'waiting')",
                    rusqlite::params![window, number], |r| r.get(0),
                ).optional()?;
                let Some(task) = task else { return Ok(false); };
                store.db.execute("INSERT INTO question_resume_anchor (participant_id, task_id) VALUES (?1, ?2)", rusqlite::params![window, task])?;
                let anchor = -store.db.last_insert_rowid();
                crate::holding::put_holding(store, window, task, anchor, 0, None, None)?;
                return Ok(true);
            };
            if !holding.resumable || holding.task_number != number {
                return Ok(false);
            }
            let changed = store.db.execute(
                "UPDATE question_holding SET closed = 0, run_id = ?1
                 WHERE participant_id = ?2 AND task_id = ?3 AND first_brief_id = ?4 AND closed = 2
                   AND EXISTS (SELECT 1 FROM task t JOIN participant p ON p.id = ?2
                     JOIN project project ON project.id = t.project_id
                     WHERE t.id = ?3 AND t.assignee_id = ?2 AND p.project_id = t.project_id
                       AND p.left_at IS NULL AND t.deleted_at IS NULL AND project.state = 'open'
                       AND t.state IN ('working', 'waiting'))",
                rusqlite::params![
                    store.question_run,
                    window,
                    holding.task_id,
                    holding.first_brief
                ],
            )?;
            Ok(changed == 1)
        })
    }

    /// The newly opened physical window can start before its host replies.
    pub fn resume_question_holding_for_task(
        &mut self,
        window: i64,
        task: i64,
    ) -> Result<Option<(i64, bool)>, LedgerError> {
        let number: Option<i64> = self
            .store
            .db
            .query_row("SELECT number FROM task WHERE id = ?", [task], |r| r.get(0))
            .optional()?;
        match number {
            Some(number) => Ok(Some((
                number,
                self.resume_question_holding(window, number)?,
            ))),
            None => Ok(None),
        }
    }

    /// The prospectively recorded task last handed to a window.
    pub fn question_holding(
        &self,
        window: i64,
    ) -> Result<Option<crate::WindowHolding>, LedgerError> {
        crate::holding::of(&self.store, window)
    }

    /// Whether this exact window and holding still match.
    pub fn question_holding_matches(
        &self,
        window: i64,
        task: Option<i64>,
        first_brief: Option<i64>,
    ) -> Result<bool, LedgerError> {
        crate::holding::matches(&self.store, window, task, first_brief)
    }

    /// A real window ended; it no longer owns either task or taskless questions.
    pub fn close_question_window(
        &mut self,
        window: i64,
        in_flight: Option<i64>,
    ) -> Result<Vec<i64>, LedgerError> {
        let deferred = self.store.write(|store| {
            let mut deferred = Vec::new();
            let project_closed: bool = store.db.query_row(
                "SELECT project.state = 'suspended' FROM participant p JOIN project ON project.id=p.project_id WHERE p.id=?",
                [window], |r| r.get(0),
            ).optional()?.unwrap_or(false);
            if project_closed {
                let questions: Vec<(i64, i64)> = store.db.prepare(
                    "SELECT question_id, task_id FROM question_binding WHERE participant_id=? AND task_id IS NOT NULL AND closed=0 AND run_id=? ORDER BY question_id"
                )?.query_map(rusqlite::params![window, store.question_run], |r| Ok((r.get(0)?,r.get(1)?)))?
                    .collect::<rusqlite::Result<_>>()?;
                for (question, task) in questions {
                    let place = crate::holding::task_place(store, Some(task))?;
                    deferred.extend(crate::holding::close_project_question(store, question, &place, in_flight, crate::holding::ProjectWindowEnd::Close)?);
                }
            }
            crate::holding::close_previous_for_window(store, window, None, None)?;
            if let Some(h) = crate::holding::of(store, window)? {
                if h.active {
                    deferred.extend(crate::holding::close_deferring(
                        store,
                        window,
                        Some(h.task_id),
                        None,
                        in_flight,
                    )?);
                    store.db.execute(
                        "UPDATE question_holding SET closed = 2, ended_at = NULL WHERE participant_id = ?1 AND task_id = ?2 AND first_brief_id = ?3 AND closed = 1",
                        rusqlite::params![window, h.task_id, h.first_brief],
                    )?;
                }
            }
            deferred.extend(crate::holding::close_deferring(
                store, window, None, None, in_flight,
            )?);
            Ok(deferred)
        })?;
        Ok(deferred)
    }

    /// Finish a closed window's in-flight answers after the old paste's receipt
    /// was checked. A delivered answer is never returned as undelivered.
    pub fn settle_closed_window_answers(&mut self, answers: &[i64]) -> Result<(), LedgerError> {
        self.store.write(|store| {
            for answer in answers {
                let place = crate::holding::answer_place(store, *answer)?;
                crate::holding::return_answer(store, *answer, &place)?;
            }
            Ok(())
        })
    }
    /// Answers this reader did not write and whose original holding has ended.
    pub fn returned_answers_hidden_from(
        &self,
        project: i64,
        reader: i64,
    ) -> Result<Vec<i64>, LedgerError> {
        let candidates: Vec<(i64, i64, String, Option<String>)> = self.store.db.prepare(
            "SELECT a.id, a.reply_to, a.state, a.reason FROM message a
             JOIN question_binding b ON b.question_id = a.reply_to
             WHERE a.project_id = ?1 AND a.kind = 'answer' AND a.sender_id IS NOT ?2
               AND (a.state IN ('queued', 'delivering') OR (a.state = 'cancelled' AND a.reason LIKE 'returned in m-%')) ORDER BY a.id"
        )?.query_map(rusqlite::params![project, reader], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?.collect::<rusqlite::Result<_>>()?;
        let mut hidden = Vec::new();
        for (answer, question, state, _) in candidates {
            if state == "cancelled"
                || crate::holding::question_is_live(&self.store, question)? == Some(false)
            {
                hidden.push(answer);
            }
        }
        Ok(hidden)
    }

    /// Whether participant `reader` of `project` may read message `message` whole, by ids
    /// ([`crate::messages::may_read`]): false for a message or a reader that does not exist.
    pub fn may_read(&self, project: i64, reader: i64, message: i64) -> Result<bool, LedgerError> {
        let Ok(reader) = self.store.participant_row(reader) else {
            return Ok(false);
        };
        let Some(message) = self.store.message(message)? else {
            return Ok(false);
        };
        if reader.project_id != project {
            return Ok(false);
        }
        crate::messages::may_read(&self.store, &reader, &message)
    }

    /// Each removal that told coordinator `heir` of `project`, and where its summary stands:
    /// none for a participant of another project or none at all.
    pub fn summaries_for(
        &self,
        project: i64,
        heir: i64,
    ) -> Result<Vec<crate::SummaryOf>, LedgerError> {
        match self.store.participant_row(heir) {
            Ok(row) if row.project_id == project => {
                crate::handover::summaries_for(&self.store, heir)
            }
            Ok(_) => Ok(Vec::new()),
            Err(failure) if failure.code() == Some("unknown-participant") => Ok(Vec::new()),
            Err(failure) => Err(failure),
        }
    }

    /// Open questions already received by the chief, and their last reminder.
    pub fn waiting_questions(&self, project: i64) -> Result<Vec<crate::QuestionWait>, LedgerError> {
        crate::waiting_questions::waiting(&self.store, project)
    }

    /// Atomically record a reminder if its question and cursor still stand.
    /// `expected` is the wait as it was read ([`crate::QuestionWait::expected`]): its holder,
    /// its last reminder and its clock are read again inside the write, and a difference sends
    /// nothing.
    pub fn remind_question(
        &mut self,
        project: i64,
        question: i64,
        expected: &crate::Expected,
        note: &NewNote,
    ) -> Result<Option<MessageView>, LedgerError> {
        crate::waiting_questions::remind(&mut self.store, project, question, expected, note)
    }

    /// Why `message`, a reminder, is not shown to its recipient now: not listed,
    /// served or received ([`Ledger::readable_inbox`], [`Ledger::receive_read`]).
    /// None for a reminder it is shown, and for any other message. Asking changes
    /// nothing.
    pub fn reminder_withheld(&self, message: i64) -> Result<Option<crate::Withheld>, LedgerError> {
        crate::waiting_questions::withheld(&self.store, message)
    }

    /// One message, or none.
    pub fn message(&self, id: i64) -> Result<Option<MessageView>, LedgerError> {
        self.store.message(id)
    }

    /// Withdraws `message` where it is a note of ConsensFlow's own that is still
    /// queued, with `reason`: whether it was. What a Resume wrote of a window's
    /// state then, and its window never came to be given, is judged again at the next
    /// Resume, and withdrawn where it no longer holds (T-814).
    pub fn withdraw_note(
        &mut self,
        message: &MessageView,
        reason: &str,
    ) -> Result<bool, LedgerError> {
        messages::withdraw_queued_note(&mut self.store, message, reason)
    }

    /// A note from a participant, or from ConsensFlow itself.
    pub fn note(&mut self, project_id: i64, note: &NewNote) -> Result<MessageView, LedgerError> {
        #[cfg(feature = "test-support")]
        self.watched("note", None)?;
        messages::note(&mut self.store, project_id, note)
    }

    /// A note of ConsensFlow's own, on no task, to participant `to` by its id: the row and its
    /// `message.sent` are what [`Ledger::note`] writes to its handle. A coordinator's seat notes
    /// (a hand-over, the ask before a switch) go so, never to a handle another may hold later.
    pub fn seat_note(
        &mut self,
        project_id: i64,
        to: i64,
        body: &str,
    ) -> Result<MessageView, LedgerError> {
        #[cfg(feature = "test-support")]
        self.watched("note", None)?;
        messages::seat_note(&mut self.store, project_id, to, body)
    }

    /// What `word`, the first of participant `caller`'s words, names as an address of
    /// coordinators' mail (`messages::mail`): none where it is no address, and the command is
    /// what it is on main.
    pub fn mail_address(
        &self,
        project: i64,
        caller: i64,
        word: &str,
    ) -> Result<Option<crate::Address>, LedgerError> {
        let caller = self.store.participant_row(caller)?;
        messages::address_of(&self.store, project, &caller, word)
    }

    /// A named note from coordinator `from`: no task, to the coordinator `to` names.
    pub fn note_named(
        &mut self,
        project: i64,
        from: i64,
        to: &crate::Address,
        body: &str,
    ) -> Result<MessageView, LedgerError> {
        messages::note_named(&mut self.store, project, from, to, body)
    }

    /// A named question from coordinator `from`: no task, to the coordinator `to` names.
    pub fn ask_named(
        &mut self,
        project: i64,
        from: i64,
        to: &crate::Address,
        body: &str,
    ) -> Result<MessageView, LedgerError> {
        messages::ask_named(&mut self.store, project, from, to, body)
    }

    /// A question of fact from coordinator `from` to the window of T-`number`, which
    /// `live(member, number)` says is open on it in the generation it answers, asked in the write.
    pub fn ask_fact(
        &mut self,
        project: i64,
        from: i64,
        number: i64,
        body: &str,
        live: &dyn Fn(i64, i64) -> Option<i64>,
    ) -> Result<MessageView, LedgerError> {
        messages::ask_fact(&mut self.store, project, from, number, body, live)
    }

    /// Every fact to `participant` not yet in a window that may go no more, `live(number)` being
    /// the generation of its window open on T-`number` now (none where none is): cancelled, and
    /// each asker told.
    pub fn cancel_stale_facts(
        &mut self,
        participant: i64,
        live: &dyn Fn(i64) -> Option<i64>,
    ) -> Result<Vec<i64>, LedgerError> {
        messages::cancel_stale_facts(&mut self.store, participant, live)
    }

    /// Whether the project has ever had a lead, one that left included.
    pub fn had_a_lead(&self, project: i64) -> Result<bool, LedgerError> {
        messages::had_a_lead(&self.store, project)
    }

    /// The facts ever put to `participant`'s windows: the turns they began are no task's.
    pub fn facts_to(&self, participant: i64) -> Result<Vec<i64>, LedgerError> {
        messages::facts_to(&self.store, participant)
    }

    /// Where fact `message` of `project` went (`{ task, taskId, window, generation }`), none
    /// for any other message.
    pub fn fact_of(&self, project: i64, message: i64) -> Result<Option<Value>, LedgerError> {
        messages::fact_of(&self.store, project, message)
    }

    /// A note that reports the ended turn `turn` of a window (see `questions_to_report`).
    pub fn report_note(
        &mut self,
        project_id: i64,
        note: &NewNote,
        turn: &str,
    ) -> Result<MessageView, LedgerError> {
        messages::report_note(&mut self.store, project_id, note, turn)
    }

    /// A note from ConsensFlow that asks its reader no decision: to a chief it is shown, not
    /// typed, and `aside` is what its task's line says of it until the task moves on or the
    /// thing described ends ([`crate::TaskView::aside`]); to anyone else it goes as
    /// [`Ledger::note`]'s does.
    pub fn show(
        &mut self,
        project_id: i64,
        note: &NewNote,
        aside: &str,
    ) -> Result<MessageView, LedgerError> {
        #[cfg(feature = "test-support")]
        self.watched("note", None)?;
        messages::show(&mut self.store, project_id, note, aside)
    }

    /// What T-`number`'s line says now: its newest note shown, not typed, that holds.
    pub fn aside_note(
        &self,
        project_id: i64,
        number: i64,
    ) -> Result<Option<MessageView>, LedgerError> {
        crate::tasks::aside_note(&self.store, project_id, number)
    }

    /// End this shown note when what it describes ends; other asides stay active.
    pub fn end_aside(&mut self, project_id: i64, aside: i64) -> Result<(), LedgerError> {
        crate::tasks::end_aside(&mut self.store, project_id, aside)
    }

    /// A worker held again: update the shown line and count the re-hold, without
    /// restarting its stretch. False where the shown note no longer holds.
    pub fn renew_aside(
        &mut self,
        project_id: i64,
        aside: i64,
        said: &str,
    ) -> Result<bool, LedgerError> {
        crate::tasks::renew_aside(&mut self.store, project_id, aside, said)
    }

    /// The worker exchanged a message and held: start a new stretch on the same line.
    /// False where the shown note no longer holds.
    pub fn restart_aside(
        &mut self,
        project_id: i64,
        aside: i64,
        said: &str,
    ) -> Result<bool, LedgerError> {
        crate::tasks::restart_aside(&mut self.store, project_id, aside, said)
    }

    /// Carry an existing hold stretch into a newly shown note after a typed hold.
    pub fn carry_aside(
        &mut self,
        project_id: i64,
        aside: i64,
        since: &str,
        reholds: i64,
        previous: Option<(i64, &str)>,
    ) -> Result<bool, LedgerError> {
        crate::tasks::carry_aside(&mut self.store, project_id, aside, since, reholds, previous)
    }

    /// The shown note `aside`, whose line a move of its task ended, says it again on the
    /// task's line from now, nothing typed and no row more (a wait of many tries, told
    /// once). False where it holds already, or it was never shown.
    pub fn show_again(&mut self, project_id: i64, aside: i64) -> Result<bool, LedgerError> {
        crate::tasks::show_again(&mut self.store, project_id, aside)
    }

    /// Send a due reminder if `stretch` and `previous` still match the shown note.
    /// None if a new stretch began, another look sent one, or the aside no longer holds.
    pub fn remind_of_aside(
        &mut self,
        project_id: i64,
        aside: i64,
        stretch: i64,
        previous: Option<i64>,
        note: &NewNote,
    ) -> Result<Option<MessageView>, LedgerError> {
        #[cfg(feature = "test-support")]
        self.watched("note", None)?;
        crate::tasks::remind_of_aside(&mut self.store, project_id, aside, stretch, previous, note)
    }

    /// [`Ledger::tell_closed`], shown and not typed to a chief, `aside` its words on the
    /// task's line, where it joins no note of failures still queued.
    pub fn show_closed(
        &mut self,
        project_id: i64,
        note: &NewNote,
        aside: &str,
    ) -> Result<MessageView, LedgerError> {
        #[cfg(feature = "test-support")]
        self.watched("note", None)?;
        crate::tasks::show_closed(&mut self.store, project_id, note, aside)
    }

    /// The note that a task's window closed, from ConsensFlow to the requester of the task:
    /// a line of the note still queued for the requester that tells of several tasks that
    /// failed alike, where `note.task` is one of them, and a note of its own anywhere else.
    pub fn tell_closed(
        &mut self,
        project_id: i64,
        note: &NewNote,
    ) -> Result<MessageView, LedgerError> {
        #[cfg(feature = "test-support")]
        self.watched("note", None)?;
        crate::tasks::tell_closed(&mut self.store, project_id, note)
    }

    /// A note from ConsensFlow to `to`, about no task, that says its
    /// conversation `role` again, in the words `body`: the ledger knows it for a
    /// replacement of a role from then on ([`Ledger::role_notes_to`]), and records
    /// the role as told when the note is confirmed
    /// ([`Ledger::confirm_delivery_telling`]).
    pub fn note_role(
        &mut self,
        project_id: i64,
        to: &str,
        body: &str,
        role: &str,
    ) -> Result<MessageView, LedgerError> {
        messages::note_role(&mut self.store, project_id, to, body, role)
    }

    /// The ids of the replacements of a role written to a participant, whatever
    /// became of them, oldest first.
    pub fn role_notes_to(&self, participant_id: i64) -> Result<Vec<i64>, LedgerError> {
        messages::role_notes_to(&self.store, participant_id)
    }

    /// The role text a note says its recipient ([`Ledger::note_role`]); none
    /// for a message that says no role, or no message.
    pub fn role_of_note(&self, message_id: i64) -> Result<Option<String>, LedgerError> {
        messages::role_of_note(&self.store, message_id)
    }

    /// ConsensFlow tells `to` that T-`number` is paused and why, when a stall
    /// paused it: a note of the task alone, which the other stalls of the
    /// pass join ([`Ledger::join_pause_note`]).
    pub fn note_pause(
        &mut self,
        project_id: i64,
        to: &str,
        number: i64,
        because: &str,
    ) -> Result<MessageView, LedgerError> {
        messages::note_pause(&mut self.store, project_id, to, number, because, false)
    }

    /// ConsensFlow tells `to` that T-`number` is held with `handle`, out of
    /// quota until `until`, when it holds the task. The ledger writes the
    /// words, and tells the requester again when the daemon resumes the task.
    pub fn note_hold(
        &mut self,
        project_id: i64,
        to: &str,
        number: i64,
        handle: &str,
        until: &str,
    ) -> Result<MessageView, LedgerError> {
        messages::note_hold(&mut self.store, project_id, to, number, handle, until)
    }

    /// ConsensFlow tells `to` that T-`number` is held with `handle` because its
    /// account is unavailable (MUS-23): no reset, only the human's word. What it was is said
    /// from the closed `form` alone (T-2367).
    pub fn note_hold_unavailable(
        &mut self,
        project_id: i64,
        to: &str,
        number: i64,
        handle: &str,
        form: Option<cf_proto::hold::HoldForm>,
    ) -> Result<MessageView, LedgerError> {
        messages::note_hold_unavailable(&mut self.store, project_id, to, number, handle, form)
    }

    /// Tell a context-bound task's requester about its configured backup and the fresh-window tradeoff.
    pub fn note_bound_hold(
        &mut self,
        project_id: i64,
        note: &crate::BoundHoldNote<'_>,
    ) -> Result<MessageView, LedgerError> {
        messages::note_bound_hold(&mut self.store, project_id, note)
    }

    /// Guidance since the latest pause, and the project event watermark. A cached note can be
    /// reused when no newer pause exists; event order also distinguishes equal-time holds.
    pub fn bound_backup_notice(
        &self,
        project_id: i64,
        number: i64,
        backup: &str,
        cached: Option<(i64, i64)>,
    ) -> Result<(Option<i64>, i64), LedgerError> {
        let task = self.store.task_row(project_id, number)?;
        let marker = format!("Its configured backup is @{backup} ");
        let latest: i64 = self.store.db.query_row(
            "SELECT coalesce(max(id), 0) FROM event WHERE project_id=?",
            [project_id],
            |row| row.get(0),
        )?;
        if let Some((note, watermark)) = cached {
            let note_live: bool = self.store.db.query_row(
                "SELECT EXISTS(SELECT 1 FROM message WHERE id=?1 AND task_id=?2 AND sender_id IS NULL AND kind='note'
                 AND state IN ('queued','delivering','delivered','read') AND instr(body, ?3)>0)",
                rusqlite::params![note, task.id, marker], |row| row.get(0),
            )?;
            let paused_again: bool = self.store.db.query_row(
                "SELECT EXISTS(SELECT 1 FROM event WHERE project_id=?1 AND id>?2 AND kind='task.state' AND json_valid(data)
                 AND json_extract(data, '$.task')=?3 AND json_extract(data, '$.to')='paused')",
                rusqlite::params![project_id, watermark, number], |row| row.get(0),
            )?;
            if note_live && !paused_again {
                return Ok((Some(note), latest));
            }
        }
        let paused: Option<i64> = self.store.db.query_row(
            "SELECT id FROM event WHERE project_id=?1 AND kind='task.state' AND json_valid(data)
               AND json_extract(data, '$.task')=?2 AND json_extract(data, '$.to')='paused'
             ORDER BY id DESC LIMIT 1",
            rusqlite::params![project_id, number], |row| row.get(0),
        ).optional()?;
        let Some(paused) = paused else {
            return Ok((None, latest));
        };
        let note = self
            .store
            .db
            .query_row(
                "SELECT m.id FROM event e JOIN message m ON m.id = CASE WHEN json_valid(e.data)
                 THEN json_extract(e.data, '$.message') END
             WHERE e.project_id=?1 AND e.id>?2 AND e.kind='message.sent'
               AND m.task_id=?3 AND m.sender_id IS NULL AND m.kind='note'
               AND m.state IN ('queued','delivering','delivered','read') AND instr(m.body, ?4)>0
             ORDER BY e.id DESC LIMIT 1",
                rusqlite::params![project_id, paused, task.id, marker],
                |row| row.get(0),
            )
            .optional()?;
        Ok((note, latest))
    }

    /// ConsensFlow tells `to` that T-`number` is held with `handle` because its model was busy,
    /// `because` (T-1112): tried again after a backoff, and handed to another free member of
    /// its tier once the tries are spent where it was given by tier (`tiered`).
    pub fn note_hold_busy(
        &mut self,
        project_id: i64,
        to: &str,
        number: i64,
        handle: &str,
        because: &str,
        tiered: bool,
    ) -> Result<MessageView, LedgerError> {
        messages::note_hold_busy(
            &mut self.store,
            project_id,
            to,
            number,
            handle,
            because,
            tiered,
        )
    }

    /// ConsensFlow tells `to` that T-`number` is held with `handle` because its harness moved
    /// its window's model on its own, `because` (MUS-24): no reset, only the human's word.
    pub fn note_hold_moved(
        &mut self,
        project_id: i64,
        to: &str,
        number: i64,
        handle: &str,
        because: &str,
    ) -> Result<MessageView, LedgerError> {
        messages::note_hold_moved(&mut self.store, project_id, to, number, handle, because)
    }

    /// A stall of the same pass adds T-`number` to the pause note `note`
    /// instead of a note of its own. None when the note cannot take it: its
    /// reader has it, or it was withdrawn.
    pub fn join_pause_note(
        &mut self,
        note: i64,
        number: i64,
        because: &str,
    ) -> Result<Option<MessageView>, LedgerError> {
        messages::join_pause_note(&mut self.store, note, number, because, false)
    }

    /// A question for a coordinator; the asker's task waits for the answer.
    pub fn ask(
        &mut self,
        project_id: i64,
        question: &NewQuestion,
    ) -> Result<MessageView, LedgerError> {
        messages::ask(&mut self.store, project_id, question)
    }

    /// The handle of T-`number`'s decider: its requester while that is a coordinator still in
    /// the project, else the chief; with no task, the chief.
    pub fn task_decider(&self, project: i64, number: Option<i64>) -> Result<String, LedgerError> {
        let task = number
            .map(|number| self.store.task_row(project, number))
            .transpose()?;
        crate::actor::question_recipient(&self.store, project, task.map(|task| task.id))
    }

    /// [`Ledger::ask`] put to `to`: with [`crate::QuestionTo::TaskGiver`], a member's question
    /// goes to the decider of the task its window holds now (`question.to` is not read).
    pub fn ask_to(
        &mut self,
        project_id: i64,
        question: &NewQuestion,
        to: &crate::QuestionTo,
    ) -> Result<MessageView, LedgerError> {
        Ok(messages::ask_placed(&mut self.store, project_id, question, to, None)?.0)
    }

    /// Place a window request and choose its holding in the same transaction.
    /// `asked_at` is when the asking process began (ms on the ledger's clock),
    /// and binds the question to the window's holding of that moment; without
    /// it the question is the holding's at its arrival. `idle_generation` is the
    /// last brief of a holding the asking token was made beside and not given. The holding
    /// chosen is the question's binding, and with [`crate::QuestionTo::TaskGiver`] its recipient
    /// is that holding's decider (`question.to` is then not read).
    #[allow(clippy::too_many_arguments)]
    pub fn ask_from_window(
        &mut self,
        project: i64,
        window: i64,
        question: &NewQuestion,
        to: &crate::QuestionTo,
        observed: Option<crate::WindowHolding>,
        launch_task: Option<(i64, i64)>,
        stamp: crate::QuestionStamp,
    ) -> Result<MessageView, LedgerError> {
        let (asked_at, idle_generation) = (stamp.asked_at, stamp.idle_generation);
        self.store.write(|store| {
            let current = crate::holding::of(store, window)?;
            let mut replaced = None;
            let selected = if let Some(at) = asked_at {
                // A stamp later than the arrival counts as the arrival: it is later than
                // every bound a holding has too, as the arrival is.
                match crate::holding::placed_at(store, window, at, idle_generation)? {
                    crate::holding::Placed::Current => match current {
                        Some(h) if crate::holding::matches(store, window, Some(h.task_id), Some(h.first_brief))? => Some(h),
                        Some(h) => return Err(crate::holding::window_task_refusal(store, window, h.task_id)?),
                        None => None,
                    },
                    crate::holding::Placed::Taskless => {
                        if current.is_none() {
                            if let Some((task, _number)) = launch_task {
                                return Err(crate::holding::window_task_refusal(store, window, task)?);
                            }
                        }
                        None
                    }
                    crate::holding::Placed::Replaced { task, first } => {
                        replaced = Some((task, first));
                        None
                    }
                    crate::holding::Placed::Refused(refusal) => return Err(refusal),
                }
            } else if let Some(old) = observed {
                if crate::holding::matches(store, window, Some(old.task_id), Some(old.first_brief))? {
                    Some(old)
                } else {
                    let restored: Option<(Option<i64>, Option<i64>)> = store.db.query_row(
                        "SELECT previous_task_id, previous_first_brief_id FROM question_handover
                         WHERE brief_id = ?1 AND participant_id = ?2 AND run_id = ?3 AND previous_closed = -1",
                        rusqlite::params![old.last_brief, window, store.question_run],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    ).optional()?;
                    match (restored, current) {
                        (Some((None, None)), None) => None,
                        (Some((Some(task), Some(first))), Some(h))
                            if h.active && h.task_id == task && h.first_brief == first
                                && crate::holding::matches(store, window, Some(task), Some(first))? => Some(h),
                        _ => return Err(crate::holding::window_task_refusal(store, window, old.task_id)?),
                    }
                }
            } else {
                if let Some((task, _number)) = launch_task {
                    return Err(crate::holding::window_task_refusal(store, window, task)?);
                }
                None
            };
            let mut placed = question.clone();
            placed.task = selected.map(|h| h.task_number);
            if let Some((task, _)) = replaced {
                placed.task = Some(store.db.query_row("SELECT number FROM task WHERE id = ?", [task], |r| r.get(0))?);
            }
            // The holding is resolved before the question is written: its binding, and its
            // recipient, are that holding's.
            let bound = match (replaced, selected) {
                (Some((task, first_brief)), _) => crate::holding::Bound::Task { task, first_brief },
                (None, Some(_)) => crate::holding::bound_now(store, window)?,
                (None, None) => crate::holding::Bound::Taskless,
            };
            Ok(messages::ask_placed(store, project, &placed, to, Some(bound))?.0)
        })
    }

    /// [`Ledger::ask`], and with the question the told notes its pause cancelled.
    pub fn ask_naming(
        &mut self,
        project_id: i64,
        question: &NewQuestion,
    ) -> Result<(MessageView, Vec<MessageView>), LedgerError> {
        messages::ask_naming(&mut self.store, project_id, question)
    }

    /// `from` tells the window of T-`number`, still queued for it, `body`: kept
    /// for the window, it goes in after the brief, and nothing is paused.
    pub fn tell_queued(
        &mut self,
        project_id: i64,
        number: i64,
        from: &str,
        body: &str,
    ) -> Result<MessageView, LedgerError> {
        messages::tell_queued(&mut self.store, project_id, number, from, body)
    }

    /// Tells T-`number`'s requester what the window of `handle` ended its turn on tell `tell`
    /// with, while the task is paused: `words`, its last complete answer after the tell, and
    /// `reply`, what it wrote first, before its first tool call, where that is other words
    /// (T-1151). A note for each tell; none where there is one.
    pub fn note_paused_answer(
        &mut self,
        project_id: i64,
        number: i64,
        handle: &str,
        tell: i64,
        reply: Option<&str>,
        words: &str,
    ) -> Result<Option<MessageView>, LedgerError> {
        messages::note_paused_answer(
            &mut self.store,
            project_id,
            number,
            handle,
            tell,
            reply,
            words,
        )
    }

    /// The task an answer's tell still has paused for the chief, if that can
    /// be proved from the ledger. Used for the answer's delivery footer.
    pub fn answer_to_current_pause(&self, answer: i64) -> Result<Option<i64>, LedgerError> {
        messages::answer_to_current_pause(&self.store, answer)
    }

    /// The tasks whose tell-answer ways on were included when this paste began. This stays
    /// true after those tasks move, so the paste can be recognised on its window's screen.
    pub fn tell_pause_ways_on(&self, paste: i64) -> Result<Vec<i64>, LedgerError> {
        messages::tell_pause_ways_on(&self.store, paste)
    }

    /// The newest note that gave T-`number`'s requester the answer of its window's turn on a
    /// tell, or is to give it, its words not taken as the result, since the task's last result
    /// to that requester before `result`: what `result`'s paste names. None where there is none.
    pub fn paused_answer_given(
        &self,
        project_id: i64,
        number: i64,
        result: i64,
    ) -> Result<Option<i64>, LedgerError> {
        messages::paused_answer_given(&self.store, project_id, number, result)
    }

    /// Whether the chief's tell to a participant's window about a task is still on its way to
    /// it: what the window said last is not the answer to it until it is in.
    pub fn tell_on_its_way(&self, participant_id: i64, task_id: i64) -> Result<bool, LedgerError> {
        messages::tell_on_its_way(&self.store, participant_id, task_id)
    }

    /// Whether a note to a participant's window about a task, told words or
    /// ConsensFlow's own, is still on its way to it: its answer is not the task's
    /// result until each is in.
    pub fn notes_waiting(&self, participant_id: i64, task_id: i64) -> Result<bool, LedgerError> {
        messages::notes_waiting(&self.store, participant_id, task_id)
    }

    /// [`Ledger::notes_waiting`] for the chief's Finish of T-`number`: the words told to
    /// its window at work that wait are not counted, as Finish withdraws them.
    pub fn notes_waiting_for_finish(
        &self,
        project_id: i64,
        number: i64,
        participant_id: i64,
    ) -> Result<bool, LedgerError> {
        let task = self.store.task_row(project_id, number)?;
        messages::notes_waiting_for_finish(&self.store, participant_id, &task)
    }

    /// Whether `message`, told words, was sent while its task's window was at work, not
    /// before the brief went in (`told_at_work`).
    pub fn sent_at_work(&self, message: &MessageView) -> Result<bool, LedgerError> {
        let Some(number) = message.task_number else {
            return Ok(false);
        };
        let task = self.store.task_row(message.project_id, number)?;
        messages::sent_at_work_of(&self.store, message, &task)
    }

    /// A launch whose first message was `carrier` is over before its window
    /// opened: when its task was called off meanwhile, whoever told the window
    /// words that rode in it hears that the window never had them.
    pub fn launch_called_off(&mut self, carrier: i64) -> Result<(), LedgerError> {
        messages::launch_called_off(&mut self.store, carrier)
    }

    /// The words told to T-`number`'s windows that no window ever had, oldest
    /// first: what calling the task off now drops.
    pub fn told_unreceived(
        &self,
        project_id: i64,
        number: i64,
    ) -> Result<Vec<MessageView>, LedgerError> {
        messages::told_unreceived(&self.store, project_id, number)
    }

    /// The answer to a question, from participant `from`: in words (`body`) or by `choices`.
    pub fn answer(
        &mut self,
        question_id: i64,
        from: i64,
        body: Option<&Value>,
        choices: Option<&Value>,
    ) -> Result<MessageView, LedgerError> {
        messages::answer(&mut self.store, question_id, from, body, choices)
    }

    /// A door asks for the answer to its question, as the one who asked it:
    /// the answer, claimed for it; none yet; or the door is shut.
    pub fn claim_answer(&mut self, question_id: i64, asker: i64) -> Result<Claim, LedgerError> {
        messages::claim_answer(&mut self.store, question_id, asker)
    }

    /// A door says whether it handed the answer it claimed to its harness, as
    /// the one the answer was for.
    pub fn settle_claim(
        &mut self,
        answer_id: i64,
        recipient: i64,
        received: bool,
    ) -> Result<(), LedgerError> {
        messages::settle_claim(&mut self.store, answer_id, recipient, received)
    }

    /// Holds a one-shot hand-over that is over for its missing record receipt: a whole inbox
    /// read receives it from now on, and one its receipt kept from before receives it now
    /// ([`ReceiptHold`]).
    pub fn hold_for_receipt(&mut self, message_id: i64) -> Result<ReceiptHold, LedgerError> {
        messages::hold_for_receipt(&mut self.store, message_id)
    }

    /// The one-shot hand-over of message `message_id`, on its way, is over by the end of the
    /// window it was written into: its receipt says `handoffFinished`. Whether it was written.
    pub fn hand_over_ended(&mut self, message_id: i64) -> Result<bool, LedgerError> {
        messages::hand_over_ended(&mut self.store, message_id)
    }

    /// Messages of `recipient` among `ids` that `cf` served whole are received,
    /// as the way they were served receives them (`Read`): how many were. An ordinary
    /// paste still on its way keeps the read until its delivery ends; a one-shot
    /// handoff held for its receipt can be settled by a subsequent whole inbox read.
    /// A role printed in the inbox is its part 1 of 1 printed in the window whose
    /// `cf` is `cf` ([`Ledger::receive_read_part`]: refused where it prints in more).
    pub fn receive_read(
        &mut self,
        recipient: i64,
        ids: &[i64],
        via: Read,
        cf: &CfWord,
    ) -> Result<usize, LedgerError> {
        messages::receive_read(&mut self.store, recipient, ids, via, cf)
    }

    /// `cf inbox read` printed whole part `part` (the first is 1) of `of` of the note `id`,
    /// a role, to `recipient`, in the window whose `cf` is `cf`: `of` is refused (400
    /// `invalid-read`) where it is not the number of parts that window's `cf` prints the note
    /// in (`cf_base::role_read::role_parts`). The role is read once every part of it was
    /// printed in the conversation it goes to, whatever state the note was in at each, and
    /// told once its paste is confirmed too. How many messages were received.
    pub fn receive_read_part(
        &mut self,
        recipient: i64,
        id: i64,
        part: usize,
        of: usize,
        via: Read,
        cf: &CfWord,
    ) -> Result<usize, LedgerError> {
        messages::receive_read_part(&mut self.store, recipient, id, part, of, via, cf)
    }

    /// The claims no door acknowledged on answers for a participant are voided,
    /// for `because`.
    pub fn release_claims(
        &mut self,
        participant_id: i64,
        because: &str,
    ) -> Result<(), LedgerError> {
        messages::release_claims(&mut self.store, participant_id, because)
    }

    /// Every claim of every window is voided: no door survives a start.
    pub fn release_all_claims(&mut self) -> Result<(), LedgerError> {
        messages::release_all_claims(&mut self.store)
    }

    /// The participants something waits on, each once.
    pub fn with_work(&self, project_id: i64) -> Result<Vec<i64>, LedgerError> {
        messages::with_work(&self.store, project_id)
    }

    /// The head of a participant's queue that may go now, or none.
    pub fn next_delivery(&self, participant_id: i64) -> Result<Option<MessageView>, LedgerError> {
        #[cfg(feature = "test-support")]
        self.watched("next_delivery", Some(participant_id))?;
        messages::next_delivery(&self.store, participant_id)
    }

    /// `message_id`, if it may go by every rule the head of the participant's
    /// queue goes by, whatever waits before it: for a message the engine puts
    /// ahead of the queue.
    pub fn next_delivery_of(
        &self,
        participant_id: i64,
        message_id: i64,
    ) -> Result<Option<MessageView>, LedgerError> {
        messages::next_delivery_of(&self.store, participant_id, message_id)
    }

    /// A message's delivery into its window begins: it, and the rows its paste carries.
    pub fn begin_delivery(&mut self, message_id: i64) -> Result<Begun, LedgerError> {
        messages::begin_delivery(&mut self.store, message_id, None)
    }

    /// [`Ledger::begin_delivery`], its `delivery.begun` saying what the look that let
    /// the message go read of the window (`look`: the pacing's evidence).
    pub fn begin_delivery_looked(
        &mut self,
        message_id: i64,
        look: &Value,
    ) -> Result<Begun, LedgerError> {
        messages::begin_delivery(&mut self.store, message_id, Some(look))
    }

    /// The questions a participant's window has open on a task that the turn which just ended
    /// is to be reported on (see `questions_to_report`). Empty otherwise.
    pub fn questions_to_report(
        &self,
        participant_id: i64,
        task_id: i64,
        turn: &str,
    ) -> Result<Vec<i64>, LedgerError> {
        messages::questions_to_report(&self.store, task_id, participant_id, turn)
    }

    /// The newest message pasted into a participant's window about a task and proved.
    pub fn last_pasted(
        &self,
        participant_id: i64,
        task_id: i64,
    ) -> Result<Option<MessageView>, LedgerError> {
        messages::last_pasted(&self.store, participant_id, task_id)
    }

    /// The id of the newest message a participant's window was given and its
    /// record showed (`delivered` or `read`).
    pub fn last_given(&self, participant_id: i64) -> Result<Option<i64>, LedgerError> {
        messages::last_given(&self.store, participant_id)
    }

    /// The `limit` messages last pasted into a participant's window, newest first,
    /// each with the rows its paste carried.
    pub fn last_pastes(&self, participant_id: i64, limit: i64) -> Result<Vec<Begun>, LedgerError> {
        messages::last_pastes(&self.store, participant_id, limit)
    }

    /// The id of the newest note the engine wrote `recipient_id` after the
    /// message `after` whose words hold `words`.
    pub fn note_since(
        &self,
        recipient_id: i64,
        after: i64,
        words: &str,
    ) -> Result<Option<i64>, LedgerError> {
        messages::note_since(&self.store, recipient_id, after, words)
    }

    /// The receipt of a delivered message is forgotten, as Node's ledger left one
    /// (`null`): for the engine's tests of a delivery whose arrival nothing names.
    #[cfg(feature = "test-support")]
    pub fn forget_receipt(&mut self, message_id: i64) -> Result<(), LedgerError> {
        messages::forget_receipt(&mut self.store, message_id)
    }

    /// The first task message a participant's window received about a task on
    /// its own, with what its paste carried.
    pub fn first_received(
        &self,
        participant_id: i64,
        task_id: i64,
    ) -> Result<Option<Begun>, LedgerError> {
        messages::first_received(&self.store, participant_id, task_id)
    }

    /// The harness's own record proves the message arrived.
    pub fn confirm_delivery(
        &mut self,
        message_id: i64,
        receipt: Option<&Value>,
    ) -> Result<MessageView, LedgerError> {
        messages::confirm_delivery(&mut self.store, message_id, receipt)
    }

    /// The harness's own record proves a message that says its recipient's
    /// conversation a role ([`Ledger::note_role`]) arrived: it is confirmed and
    /// the conversation recorded as told that role, in one write.
    pub fn confirm_delivery_telling(
        &mut self,
        message_id: i64,
        receipt: Option<&Value>,
    ) -> Result<MessageView, LedgerError> {
        messages::confirm_delivery_telling(&mut self.store, message_id, receipt)
    }

    /// The transport lets a hand-over begun go to its window now, after every wait
    /// of its own, if the project is open, the message still on its way, and each
    /// row of `carried` (what its paste was begun with) still riding in it: then
    /// they are the window's, marked handed in this write.
    pub fn admit(&mut self, message_id: i64, carried: &[i64]) -> Result<HandOver, LedgerError> {
        messages::admit(&mut self.store, message_id, carried, false)
    }

    /// Record that the daemon has started handing a task brief to its harness.
    pub fn question_brief_handed_over(&mut self, message_id: i64) -> Result<(), LedgerError> {
        self.store.write(|store| {
            let delivering = store
                .db
                .prepare(
                    "SELECT 1 FROM message WHERE id = ? AND kind = 'task' AND state = 'delivering'",
                )?
                .exists([message_id])?;
            if delivering {
                crate::holding::hand_brief(store, message_id)?;
            }
            Ok(())
        })
    }

    /// A request with the token a window was launched with proves its process
    /// ran with this brief, which may be before the host acknowledges the open:
    /// the holding it makes began with the brief's admission.
    pub fn question_launch_handed_over(&mut self, message_id: i64) -> Result<(), LedgerError> {
        self.store.write(|store| {
            let delivering = store
                .db
                .prepare(
                    "SELECT 1 FROM message WHERE id = ? AND kind = 'task' AND state = 'delivering'",
                )?
                .exists([message_id])?;
            if delivering {
                crate::holding::hand_brief_launched(store, message_id)?;
            }
            Ok(())
        })
    }

    /// A transport refused a brief after its send began. Restore the earlier
    /// holding and rebind, or close, questions asked during the attempt.
    pub fn question_brief_refused(&mut self, message_id: i64) -> Result<(), LedgerError> {
        self.store
            .write(|store| crate::holding::retract_brief(store, message_id))
    }

    /// Finalize the earlier holding after the started send succeeds.
    pub fn question_brief_confirmed(&mut self, message_id: i64) -> Result<(), LedgerError> {
        self.store
            .write(|store| crate::holding::confirm_brief(store, message_id))
    }

    /// The send's admission is unknown; old answers must not remain silent.
    pub fn question_brief_uncertain(&mut self, message_id: i64) -> Result<(), LedgerError> {
        self.store
            .write(|store| crate::holding::uncertain_brief(store, message_id))
    }

    /// Record an authenticated transport report, even if the task ended
    /// between the transport's admission and its report.
    pub fn question_brief_reported(&mut self, message_id: i64) -> Result<(), LedgerError> {
        self.store
            .write(|store| crate::holding::reported_brief(store, message_id))
    }

    /// Whether an Enter may send a paste already handed over: its words cannot be
    /// prepared again, even if a tell's pause changed after the hand-over.
    pub fn admit_again(
        &mut self,
        message_id: i64,
        carried: &[i64],
    ) -> Result<HandOver, LedgerError> {
        messages::admit(&mut self.store, message_id, carried, true)
    }

    /// The first row of `carried` (what the paste of `message_id`, handed over
    /// already, was begun with) that its window has since, read or delivered: a
    /// sign the window took the paste. None while it has none of them.
    pub fn received_of(
        &self,
        message_id: i64,
        carried: &[i64],
    ) -> Result<Option<i64>, LedgerError> {
        messages::received_of(&self.store, message_id, carried)
    }

    /// The window's record shows a paste whose Enter the engine withheld: the human
    /// sent what the box held. The message, waiting again or withdrawn since, is
    /// begun and confirmed in one write, `receipt` its receipt, with the rows of
    /// `held` riding in it again; with `telling`, its conversation is recorded as
    /// told the role it says.
    pub fn confirm_sent_by_hand(
        &mut self,
        message_id: i64,
        held: &[i64],
        receipt: &Value,
        telling: bool,
    ) -> Result<Option<MessageView>, LedgerError> {
        #[cfg(feature = "test-support")]
        self.watched("confirm_sent_by_hand", Some(message_id))?;
        messages::confirm_sent_by_hand(&mut self.store, message_id, held, receipt, telling)
    }

    /// The messages of a project whose hand-over has begun at their window and is
    /// not over: let go by their transport, or claimed by a question's door.
    pub fn handed_over(&self, project_id: i64) -> Result<Vec<i64>, LedgerError> {
        messages::handed_over(&self.store, project_id)
    }

    /// A message not yet delivered that no longer applies.
    pub fn cancel_message(
        &mut self,
        message_id: i64,
        reason: &str,
    ) -> Result<MessageView, LedgerError> {
        messages::cancel_message(&mut self.store, message_id, reason)
    }

    /// A delivery queued again; `refund` gives back its attempt. A pause note
    /// naming a task that moved on while it was on its way leaves it, and says
    /// its warning again.
    pub fn retry_delivery(
        &mut self,
        message_id: i64,
        reason: &str,
        refund: bool,
    ) -> Result<MessageView, LedgerError> {
        #[cfg(feature = "test-support")]
        self.watched("retry_delivery", Some(message_id))?;
        messages::retry_delivery(&mut self.store, message_id, reason, refund, None, true)
    }

    /// [`Ledger::retry_delivery`], its `delivery.retried` saying what the engine's look
    /// read of the window (`look`, CMT-08).
    pub fn retry_delivery_looked(
        &mut self,
        message_id: i64,
        reason: &str,
        refund: bool,
        look: &Value,
    ) -> Result<MessageView, LedgerError> {
        #[cfg(feature = "test-support")]
        self.watched("retry_delivery", Some(message_id))?;
        messages::retry_delivery(
            &mut self.store,
            message_id,
            reason,
            refund,
            Some(look),
            true,
        )
    }

    /// [`Ledger::retry_delivery`] with its attempt given back and no `delivery.retried`:
    /// the same refusal said again (a harness that refuses a message while it is at work,
    /// each time it is asked), which its first refusal logged already.
    pub fn requeue_unlogged(
        &mut self,
        message_id: i64,
        reason: &str,
    ) -> Result<MessageView, LedgerError> {
        messages::retry_delivery(&mut self.store, message_id, reason, true, None, false)
    }

    /// When the delivery of message `message_id` on its way began (its last
    /// `delivery.begun`): none while it is not on its way.
    pub fn delivery_begun_at(&self, message_id: i64) -> Result<Option<String>, LedgerError> {
        messages::delivery_begun_at(&self.store, message_id)
    }

    /// Message `message_id`, on its way, is taken for arrived though its window's
    /// record shows it only in an item the proof cannot match (3.0.7 chief-meeting,
    /// CMT-23): never pasted again, `delivery.unproven` keeps `shape`, and `tell` says
    /// so once.
    pub fn confirm_unproven(
        &mut self,
        message_id: i64,
        item: &str,
        shape: &Value,
        tell: &[NewNote],
    ) -> Result<MessageView, LedgerError> {
        messages::confirm_unproven(&mut self.store, message_id, item, shape, tell)
    }

    /// A task message that arrived, and that its window took back out of its
    /// conversation, was not received: it is kept for the window again, and
    /// the words that resume the task carry it, with what its paste carried.
    pub fn take_back(&mut self, message_id: i64, reason: &str) -> Result<MessageView, LedgerError> {
        #[cfg(feature = "test-support")]
        self.watched("take_back", Some(message_id))?;
        messages::take_back(&mut self.store, message_id, reason)
    }

    /// A delivery given up. A task message that fails takes its task with it;
    /// an answer that fails leaves its question to be answered again, and the
    /// one who was asked is told so. A pause note naming a task that moved on
    /// while it was on its way leaves it, and says its warning again; one with
    /// no task left is withdrawn instead.
    pub fn fail_delivery(
        &mut self,
        message_id: i64,
        reason: &str,
    ) -> Result<MessageView, LedgerError> {
        messages::fail_delivery(&mut self.store, message_id, reason)
    }

    /// Message `message_id`, on its way and owed still, was turned away by its window with
    /// nothing written: handed to nobody, and pasted into no conversation, till it is admitted
    /// again; read where its recipient read it whole meanwhile. Where it stands now.
    pub fn handed_to_nobody(&mut self, message_id: i64) -> Result<Owed, LedgerError> {
        messages::handed_to_nobody(&mut self.store, message_id)
    }

    /// Message `message_id`, owed to its window as its first and handed nothing yet, before its
    /// paste: read where its recipient read it whole. Where it stands now.
    pub fn owed_unless_read(&mut self, message_id: i64) -> Result<Owed, LedgerError> {
        messages::owed_unless_read(&mut self.store, message_id)
    }

    /// Message `message_id`, on its way, goes into the conversation `conversation_id`
    /// of an open window: what a start reads for it, where the window is switched away.
    pub fn paste_into(&mut self, message_id: i64, conversation_id: i64) -> Result<(), LedgerError> {
        messages::paste_into(&mut self.store, message_id, conversation_id)
    }

    /// The native session of the conversation message `message_id` was pasted into,
    /// while it is on its way: the one its window may have been switched away from.
    pub fn pasted_into(&self, message_id: i64) -> Result<Option<String>, LedgerError> {
        messages::pasted_into(&self.store, message_id)
    }

    /// When the attempt of message `message_id` on its way now began, to the second, in
    /// milliseconds: none where it is not on its way.
    pub fn delivery_begun_ms(&self, message_id: i64) -> Result<Option<i64>, LedgerError> {
        messages::delivery_begun_ms(&self.store, message_id)
    }

    /// The messages of project `project_id` handed to their window and not shown by its record
    /// since: each with when it was handed over, in ms, oldest first.
    pub fn handed_unshown(&self, project_id: i64) -> Result<Vec<(i64, i64)>, LedgerError> {
        messages::handed_unshown(&self.store, project_id)
    }

    /// Whether message `message_id` was ever handed to a window whose harness is handed a message
    /// once ([`Ledger::note_handed_once`]).
    pub fn handed_once(&self, message_id: i64) -> Result<bool, LedgerError> {
        messages::handed_once(&self.store, message_id)
    }

    /// Notes that message `message_id` was handed to a window whose harness is handed a message
    /// once (`delivery.handed`), so that nothing hands it over again, and how its paste went
    /// where the pane host said.
    pub fn note_handed_once(
        &mut self,
        message_id: i64,
        finished: bool,
        paste: Option<&PasteReport>,
    ) -> Result<(), LedgerError> {
        messages::note_handed_once(&mut self.store, message_id, finished, paste)
    }

    /// Whether `message_id` was ever given back to its queue for `reason`.
    pub fn given_back_because(&self, message_id: i64, reason: &str) -> Result<bool, LedgerError> {
        messages::given_back_because(&self.store, message_id, reason)
    }

    /// [`Ledger::fail_delivery`], saying what it did: failed, kept for the task's
    /// resume, or withdrawn ([`GivenUp`]).
    pub fn give_up_delivery(
        &mut self,
        message_id: i64,
        reason: &str,
    ) -> Result<(MessageView, GivenUp), LedgerError> {
        messages::give_up_delivery(&mut self.store, message_id, reason, None)
    }

    /// [`Ledger::give_up_delivery`], its `delivery.failed` saying what the engine's
    /// look read of the window (`look`, CMT-08).
    pub fn give_up_delivery_looked(
        &mut self,
        message_id: i64,
        reason: &str,
        look: &Value,
    ) -> Result<(MessageView, GivenUp), LedgerError> {
        messages::give_up_delivery(&mut self.store, message_id, reason, Some(look))
    }

    /// ConsensFlow paused T-`number` as its window went away (`because`): its
    /// requester is told in a note of the pause, `join`'s where that can take it, and
    /// the words told to the window that still wait for it are named in it as waiting
    /// for the resume, `why` said once, but `except`, which the caller names itself. A
    /// task whose member's harness this build opens no window on (`harness_gone`) is
    /// told the way on that is left: no resume, but a cancel and a new task, or its
    /// finish. The note, and the words named.
    #[allow(clippy::too_many_arguments)]
    pub fn note_stall(
        &mut self,
        project_id: i64,
        number: i64,
        because: &str,
        why: &str,
        harness_gone: bool,
        join: Option<i64>,
        except: Option<i64>,
    ) -> Result<(MessageView, Vec<MessageView>), LedgerError> {
        messages::note_stall(
            &mut self.store,
            project_id,
            number,
            because,
            why,
            harness_gone,
            join,
            except,
        )
    }

    /// Tell another coordinator of a pause already told to its requester.
    pub fn note_pause_to(
        &mut self,
        project_id: i64,
        number: i64,
        to: &str,
        because: &str,
        harness_gone: bool,
    ) -> Result<MessageView, LedgerError> {
        self.store.write(|store| {
            messages::note_pause(store, project_id, to, number, because, harness_gone)
        })
    }

    /// Every message on its way to a window, oldest first.
    pub fn in_flight(&self) -> Result<Vec<MessageView>, LedgerError> {
        messages::in_flight(&self.store)
    }

    /// What is on its way to a participant, oldest first.
    pub fn pending(&self, participant_id: i64) -> Result<Vec<MessageView>, LedgerError> {
        messages::pending(&self.store, participant_id)
    }

    /// The human read a message in the app.
    pub fn mark_read(&mut self, message_id: i64) -> Result<MessageView, LedgerError> {
        messages::mark_read(&mut self.store, message_id)
    }

    /// The human passes a gated message on.
    pub fn approve_message(
        &mut self,
        message_id: i64,
        by: &str,
    ) -> Result<MessageView, LedgerError> {
        messages::approve_message(&mut self.store, message_id, by)
    }

    /// The human declines a gated message.
    pub fn decline_message(
        &mut self,
        message_id: i64,
        by: &str,
    ) -> Result<MessageView, LedgerError> {
        messages::decline_message(&mut self.store, message_id, by)
    }

    /// Every landing a 3.0.7 feature still holds at the gate, withdrawn at the startup: its owner
    /// is told once, and a second startup finds none. The ids withdrawn.
    pub fn withdraw_held_landings(&mut self) -> Result<Vec<i64>, LedgerError> {
        messages::withdraw_held_landings(&mut self.store, messages::Which::All)
    }

    /// The newest note ConsensFlow itself left the participant whose body opens with
    /// `opening`.
    pub fn newest_own_note(
        &self,
        participant_id: i64,
        opening: &str,
    ) -> Result<Option<MessageView>, LedgerError> {
        messages::newest_own_note(&self.store, participant_id, opening)
    }

    /// A participant's messages, newest first, at most `limit` (Node's default: 100).
    pub fn inbox(&self, participant_id: i64, limit: i64) -> Result<Vec<MessageView>, LedgerError> {
        messages::inbox(&self.store, participant_id, limit)
    }

    /// [`Ledger::inbox`] as its owner reads it: no reminder it is not shown
    /// ([`Ledger::reminder_withheld`]), and `limit` counts what is shown.
    pub fn readable_inbox(
        &self,
        participant_id: i64,
        limit: usize,
    ) -> Result<Vec<MessageView>, LedgerError> {
        crate::messages::readable_inbox(&self.store, participant_id, limit)
    }
}
