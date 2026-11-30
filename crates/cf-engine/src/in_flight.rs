//! What was on its way into a window when the daemon or the window went, and what
//! the window's harness recorded of it, read with no window open. A message whose
//! header ConsensFlow's copy of the window shows had arrived, and so had one the
//! harness's own record shows (the copy can lag the record): the conversation that
//! goes on holds it, so it is confirmed, never sent again. That is how a start
//! settles what the previous process left on its way, and how a window's end settles
//! the paste it went with: its program ended (a crash, a close) after its harness took
//! the paste and before a look confirmed it, or while the paste was being handed over.
//! Sent again, that paste was read twice when the conversation went on (found on
//! 2026-10-16, after the field reports of the day before: windows that closed in the
//! middle of their tasks, and a result a chief read twice). What the record does not
//! show goes back to its queue, as it always did. Where, at a start, the harness's own
//! store says its window took it, it is sent again saying so in its header
//! ([`SENT_AGAIN`]): Devin holds a paste queued behind a turn, and writes it to its record
//! only when the turn takes it in, and its window died with the app's quit, most likely
//! losing what its queue held. Its word is that the TUI took the paste, not that it
//! holds it still, and a message confirmed and lost is a result nobody reads; one read
//! twice is seen as such (the chief's call on T-280). A harness that keeps no such word
//! (all but Devin) cannot tell a paste it held queued from one it never had: what its
//! record does not show at the start is sent again with no word.
//!
//! [`SENT_AGAIN`]: crate::delivery_text::SENT_AGAIN
//!
//! And the turn a participant's record ends in, read the same way: whether the quit
//! or a Close cut it.

use std::rc::Rc;
use std::sync::Arc;

use cf_harness::contract::TurnLeft;
use cf_harness::records::{LastCall, Options, Reading, Role};
use cf_ledger::{is_told, MessageView};
use cf_proto::agents::Harness;
use cf_proto::cf_word::CfWord;
use serde_json::json;

use crate::deliveries::Delivering;
use crate::delivery_text::{
    arrival_boundary, arrived_among, delivery_text_beside, is_paste_of, marker_of, naming_the_copy,
    tell_at_work_footer,
};
use crate::dispatcher::Dispatcher;
use crate::record::Record;
use crate::runtime::{caught, returning};
use crate::seams::EngineError;

/// Why a start gives back a paste whose record does not show it, though its window's
/// harness said the window took it: it goes again saying so ([`Dispatcher::delivery_text_of`]).
pub(crate) const TOOK_BEFORE_A_RESTART: &str =
    "the daemon stopped before its record showed it, and its window took it";

impl Dispatcher {
    /// How a command starts in the window `message` is for: the bundle's own `cf` by its
    /// whole path, as that window's shell takes it ([`Roles::cf`]), or the word `cf` where
    /// its recipient is no participant of the project any more. The texts typed into the
    /// window start the commands they name with it ([`crate::delivery_text::delivery_text`]).
    ///
    /// [`Roles::cf`]: crate::seams::Roles::cf
    pub(crate) fn cf_for(&self, message: &MessageView) -> Result<CfWord, EngineError> {
        let project = self.seams.ledger.borrow().project(message.project_id)?;
        Ok(project
            .and_then(|project| {
                project
                    .participants
                    .into_iter()
                    .find(|participant| participant.id == message.recipient_id)
            })
            .map_or_else(CfWord::bare, |participant| {
                self.seams.roles.cf(&participant)
            }))
    }

    /// How `message` reads in its window, with the rows it `carried`: as it always does
    /// ([`crate::delivery_text::delivery_text`]), but for one a start gave back though its
    /// window took it ([`TOOK_BEFORE_A_RESTART`]), which says it is sent again, whatever
    /// gave it back since (Resume after Close turns a paste away at its hand-over, its
    /// project closed): that first copy may be there still. A result whose task's turn on
    /// a tell was told in a note names it, and says that it is the one to decide
    /// ([`delivery_text_beside`], T-958).
    pub(crate) fn delivery_text_of(
        &self,
        message: &MessageView,
        carried: &[MessageView],
    ) -> Result<String, EngineError> {
        let again = self
            .seams
            .ledger
            .borrow()
            .given_back_because(message.id, TOOK_BEFORE_A_RESTART)?;
        // A result whose task's turn on a tell was told in a note says which to decide.
        let told_in = match (message.kind.as_str(), message.task_number) {
            ("result", Some(number)) => self.seams.ledger.borrow().paused_answer_given(
                message.project_id,
                number,
                message.id,
            )?,
            _ => None,
        };
        let cf = self.cf_for(message)?;
        let mut text = delivery_text_beside(message, carried, &cf, again, told_in);
        text = self.with_its_copy(message.id, text)?;
        // The chief's tell sent while its task's window was at work says it stops nothing.
        if let Some(number) = message.task_number.filter(|_| carried.is_empty()) {
            let ledger = self.seams.ledger.borrow();
            let thread = ledger.task(message.project_id, number)?;
            if let Some(thread) = thread.filter(|thread| {
                is_told(message, thread.task.assignee.as_deref())
                    && matches!(thread.task.state.as_str(), "working" | "waiting")
            }) {
                if ledger.sent_at_work(message)? {
                    text.push_str(&tell_at_work_footer(
                        number,
                        &cf,
                        thread.task.state == "waiting",
                    ));
                }
            }
        }
        let paused = if message.kind == "answer" || carried.iter().any(|row| row.kind == "answer") {
            self.seams.ledger.borrow().tell_pause_ways_on(message.id)?
        } else {
            Vec::new()
        };
        for number in paused {
            // The board answer can differ from the turn's last complete answer, which
            // is what Finish takes from the window's record.
            text.push_str(&format!(
                "\n\nT-{number} is paused. To take its window's last complete answer as the result: {cf} task finish T-{number}. To send it on: {cf} task resume T-{number} \"…\"."
            ));
        }
        Ok(text)
    }

    /// `text`, message `message` as it is pasted, naming the copy where it is the first
    /// delivery into one.
    pub(crate) fn with_its_copy(&self, message: i64, text: String) -> Result<String, EngineError> {
        let copy = self
            .seams
            .ledger
            .borrow()
            .first_delivery_into_a_copy(message)?;
        Ok(match copy {
            Some(copy) => naming_the_copy(&text, &copy),
            None => text,
        })
    }

    /// Once, at start: what was on its way to a window when the previous process
    /// ended. One that arrived ([`Dispatcher::arrived`]) is confirmed; any other goes
    /// back to its queue with its attempt, as does one whose record cannot be read.
    /// What a message's paste carried goes with it either way (the ledger keeps the
    /// set of a carrier on its way when it is opened). Each is settled apart: one that
    /// fails is written down, the first is the start's answer, and the rest are settled
    /// all the same (the reviews of 2026-10-16: one brief's failure left the next on its
    /// way, with no window to watch it, and its task queued for good).
    pub(crate) async fn settle_in_flight(self: &Rc<Self>) -> Result<(), EngineError> {
        // No door lives through a start: what one claimed is the ledger's again.
        self.seams.ledger.borrow_mut().release_all_claims()?;
        let messages = self.seams.ledger.borrow().in_flight()?;
        let mut failed = None;
        for message in messages {
            if let Err(cause) = self.settle_one_in_flight(&message).await {
                match failed {
                    None => failed = Some(cause),
                    Some(_) => self.write_down(&cause),
                }
            }
        }
        failed.map_or(Ok(()), Err)
    }

    /// One message on its way at the start, settled by what showed of it, in the
    /// conversation it was pasted into, which the ledger kept (the review of 6c8fc595:
    /// a paste a conversation the human left had run was read for in the new one, given
    /// back and pasted again). The message is read again once the record is: one that is
    /// on its way no more (its task cancelled meanwhile, as the human may while the start
    /// reads) is left as it is.
    async fn settle_one_in_flight(&self, message: &MessageView) -> Result<(), EngineError> {
        let pasted = self.seams.ledger.borrow().pasted_into(message.id)?;
        let arrived = self.arrived(message, pasted.as_deref()).await?;
        // One its harness took, which its record shows only once the turn ahead of it
        // takes it in: its window, gone with the daemon's stop, most likely lost it.
        let took = match arrived {
            Some(_) => false,
            None => self.took_with_no_window(message, pasted.as_deref()).await?,
        };
        let Some(message) = self.still_delivering(message.id)? else {
            return Ok(());
        };
        match arrived {
            None => {
                let reason = if took {
                    TOOK_BEFORE_A_RESTART
                } else {
                    "the daemon stopped before it arrived"
                };
                self.seams
                    .ledger
                    .borrow_mut()
                    .retry_delivery(message.id, reason, true)?;
            }
            Some(item) => {
                self.confirm_delivered(&message, &json!({ "item": item }))?;
            }
        }
        Ok(())
    }

    /// Whether the harness of `message`'s recipient says, with no window open, that its
    /// window took the paste in the conversation it went into (`pasted`, else the
    /// participant's current one) since this attempt began ([`Records::took`]): no
    /// where it cannot tell.
    ///
    /// [`Records::took`]: cf_harness::contract::Records::took
    async fn took_with_no_window(
        &self,
        message: &MessageView,
        pasted: Option<&str>,
    ) -> Result<bool, EngineError> {
        let Some((harness, current)) = self.readable(message.recipient_id)? else {
            return Ok(false);
        };
        let Some(begun) = self.seams.ledger.borrow().delivery_begun_ms(message.id)? else {
            return Ok(false);
        };
        let session = pasted.unwrap_or(&current);
        let took = self
            .seams
            .records
            .took(harness, session, &marker_of(message.id), begun)
            .await;
        Ok(took == Some(true))
    }

    /// The paste `delivering` was on its way into a window that went: its program
    /// ended, or the window closed while its harness took it. One that arrived
    /// ([`Dispatcher::arrived`]) is confirmed; any other is settled by `otherwise`, as
    /// it was before the window's record was asked. So are the chief's first messages
    /// (its handoff, and what its launch put ahead of its queue), which `otherwise`
    /// gives back to wait for its next window, on the same conversation: one its
    /// record shows went there was given again (a review of 2026-10-16: a Codex chief
    /// that recorded its handoff and closed before a look was given it twice). So is a
    /// member's launch's first message whose window closed `with_project`, which
    /// `otherwise` gives back for the Resume: one its record shows is the conversation's
    /// already, and the Resume goes on there without it (T-1076). Any other member's
    /// launch's first message is `otherwise`'s alone: it fails with the launch, and is
    /// never pasted again. The message is read
    /// again once the record is: one that is on its way no more (its task cancelled
    /// meanwhile, or taken back) is left as it is, and the window's end goes on (a
    /// review of 2026-10-16: a confirm of a message cancelled meanwhile failed, and the
    /// chief's exit with it, which left the project open and its windows running).
    /// What the participant is may have moved on meanwhile
    /// ([`Dispatcher::still_as_it_went`]).
    pub(crate) async fn settle_gone(
        self: &Rc<Self>,
        delivering: Delivering,
        with_project: bool,
        otherwise: impl FnOnce(Delivering) -> Result<(), EngineError>,
    ) -> Result<(), EngineError> {
        if delivering.launch && !delivering.chief && !with_project {
            return otherwise(delivering);
        }
        let Some(message) = self.still_delivering(delivering.message)? else {
            return Ok(());
        };
        // The record of the conversation it was pasted into, which the window may
        // have been switched away from since (the review of c2e29f2d).
        let arrived = self
            .arrived(&message, delivering.session.as_deref())
            .await?;
        let Some(message) = self.still_delivering(message.id)? else {
            return Ok(());
        };
        match arrived {
            Some(item) => {
                self.confirm_delivered(&message, &json!({ "item": item }))?;
                self.changed();
            }
            // The copy holds its header in an item since its delivery began that is no
            // paste of it: arrived, unproven, as a look past its arrival window takes it
            // (CMT-23; T-842's P3). The window's own reading went with it, so only a
            // compaction's summary is told apart here.
            None if self.take_unproven(message.recipient_id, message.id, &|_| false)? => {}
            None => otherwise(delivering)?,
        }
        Ok(())
    }

    /// The message `id` as the ledger has it, while it is on its way.
    fn still_delivering(&self, id: i64) -> Result<Option<MessageView>, EngineError> {
        let message = self.seams.ledger.borrow().message(id)?;
        Ok(message.filter(|found| found.state == "delivering"))
    }

    /// Whether the participant of a window that went is still as the window left it
    /// once its record was read with no window open: kept, with no window asked for
    /// it since the exit began, which counted `launches` then (the window part's
    /// count). Meanwhile the human may have switched the chief, whose new window's
    /// launch begins with the switch, and whose project the old window's exit then
    /// suspended, its workers' windows closed; or opened a session's window again,
    /// whose task the old one's exit then paused (the reviews of 2026-10-16); or
    /// closed the project and resumed it, whose chief the Resume brings back as the
    /// old exit suspends it, so the chief runs in a project that is suspended (a review
    /// of 2026-10-16: a window asked for and not yet launched, its Resume reading
    /// whether the turn was cut, is counted too).
    pub(crate) fn still_as_it_went(&self, record: &Rc<Record>, launches: u64) -> bool {
        record.window.borrow().launches == launches && !self.forgotten(record)
    }

    /// The item that proves `message` reached its recipient's window: the first that
    /// is its paste ([`is_paste_of`]) in ConsensFlow's copy of the window's
    /// conversation, else in the harness's own record of it, behind the brief a fresh
    /// window is given first where it was its launch's first
    /// ([`Dispatcher::brief_given_first`]). None where neither shows it, or the record
    /// cannot be read.
    /// `pasted`, where known, is the conversation it was pasted into: its record is read
    /// where it is another than the participant's current conversation, else the current
    /// one's, as it always was.
    async fn arrived(
        &self,
        message: &MessageView,
        pasted: Option<&str>,
    ) -> Result<Option<String>, EngineError> {
        let current = self
            .seams
            .ledger
            .borrow()
            .current_conversation(message.recipient_id)?
            .and_then(|conversation| conversation.native_session);
        let pasted = pasted.filter(|pasted| current.as_deref() != Some(*pasted));
        let first = self.brief_given_first(message)?;
        let before = arrival_boundary(message);
        let copied = self
            .seams
            .ledger
            .borrow()
            .copied_items_with(message.recipient_id, &marker_of(message.id))?;
        let copied = arrived_among(
            &copied,
            before,
            |(item, _)| item,
            |(_, text)| is_paste_of(text, message.id, first.as_deref()),
        );
        match copied {
            Some((item, _)) => Ok(Some(item.clone())),
            // An `async` method: its answer reaches this a turn after it was made.
            None => match pasted {
                // Boxed, so that the work of an operation that settles it stays small.
                Some(session) => {
                    returning(Box::pin(self.recorded_paste_in(
                        message.recipient_id,
                        session,
                        message.id,
                        first,
                        before,
                    )))
                    .await
                }
                None => {
                    returning(self.recorded_paste_of(
                        message.recipient_id,
                        message.id,
                        first,
                        before,
                    ))
                    .await
                }
            },
        }
    }

    /// The first item a participant's harness recorded it was given that is
    /// the paste of `message` ([`is_paste_of`]), behind `first` where that is
    /// what its window was given ahead of it, and after `before` where the record holds
    /// it ([`arrived_among`]), read with no window open: none when none is, or when its
    /// record cannot be read.
    pub(crate) async fn recorded_paste_of(
        &self,
        participant: i64,
        message: i64,
        first: Option<String>,
        before: Option<&str>,
    ) -> Result<Option<String>, EngineError> {
        let Some((harness, session)) = self.readable(participant)? else {
            return Ok(None);
        };
        // The adapter's `record` is an `async` function, and `.catch(() =>
        // null)` made a promise of its own to wait on.
        let reading = caught(
            self.seams
                .records
                .look(harness, &session, &Options::default()),
        )
        .await;
        Ok(paste_in(&reading, message, first.as_deref(), before))
    }

    /// The record of `session`, one of a participant's harness's conversations, read
    /// with no window open: none where its harness is none an adapter opens, or the
    /// participant has no conversation.
    pub(crate) async fn record_left(
        &self,
        participant: i64,
        session: &str,
    ) -> Result<Option<Arc<Reading>>, EngineError> {
        let Some((harness, _)) = self.readable(participant)? else {
            return Ok(None);
        };
        Ok(Some(
            caught(
                self.seams
                    .records
                    .look(harness, session, &Options::default()),
            )
            .await,
        ))
    }

    /// The first item a participant's harness recorded it was given in `session`, one
    /// of its conversations, that is the paste of `message` ([`is_paste_of`]), read with
    /// no window open: none when none is, or when that record cannot be read.
    async fn recorded_paste_in(
        &self,
        participant: i64,
        session: &str,
        message: i64,
        first: Option<String>,
        before: Option<&str>,
    ) -> Result<Option<String>, EngineError> {
        let reading = self.record_left(participant, session).await?;
        Ok(reading.and_then(|reading| paste_in(&reading, message, first.as_deref(), before)))
    }

    /// Whether a participant's harness's record of its current conversation,
    /// read with no window open, ends in a turn with no end (the one the app's
    /// quit cut, or a Close), with the message that began it, or at rest; and none
    /// where it cannot tell: the record cannot, or there is none to read.
    pub(crate) async fn turn_cut(&self, participant: i64) -> Result<Option<TurnLeft>, EngineError> {
        let Some((harness, session)) = self.readable(participant)? else {
            return Ok(None);
        };
        Ok(self.seams.records.turn_cut(harness, &session).await)
    }

    /// The last tool call a participant's current conversation shows, as a line
    /// (`Record::last_call`), read with no window open: what its window was doing when it
    /// closed under its task, for the note of the close (T-823). None where the record shows
    /// no call, cannot be read, or the participant has no conversation to read.
    pub(crate) async fn last_call_of(&self, participant: i64) -> Option<Arc<LastCall>> {
        let (harness, session) = self.readable(participant).ok()??;
        self.seams.records.last_call(harness, &session).await
    }

    /// The harness's own session a participant's current conversation runs in, as the ledger
    /// has it: none when it has no conversation or no session yet. A window that quit may have
    /// printed it (`claude --resume <id>`), which its note does not take for a secret.
    pub(crate) fn native_session_of(&self, participant: i64) -> Option<String> {
        self.seams
            .ledger
            .borrow()
            .current_conversation(participant)
            .ok()??
            .native_session
            .filter(|session| !session.is_empty())
    }

    /// The harness and the session a participant's current conversation is on,
    /// where its record can be read with no window open: none when it has no
    /// conversation, no session yet, or a harness no adapter opens.
    fn readable(&self, participant: i64) -> Result<Option<(Harness, String)>, EngineError> {
        let conversation = self
            .seams
            .ledger
            .borrow()
            .current_conversation(participant)?;
        let Some(conversation) = conversation else {
            return Ok(None);
        };
        let Some(session) = conversation
            .native_session
            .filter(|session| !session.is_empty())
        else {
            return Ok(None);
        };
        Ok(Harness::from_kind(&conversation.harness)
            .filter(|_| self.seams.adapters.adapter(&conversation.harness).is_some())
            .map(|harness| (harness, session)))
    }
}

/// The first item of `reading`, a record, that is the paste of `message`
/// ([`is_paste_of`]), behind `first` where that is what its window was given ahead of
/// it, after `before` where the record holds it ([`arrived_among`]): none when none is, or
/// when the record could not be read.
fn paste_in(
    reading: &Reading,
    message: i64,
    first: Option<&str>,
    before: Option<&str>,
) -> Option<String> {
    let Reading::Known(record) = reading else {
        return None;
    };
    arrived_among(
        &record.items,
        before,
        |item| &item.id,
        |item| item.role == Role::User && is_paste_of(&item.text, message, first),
    )
    .map(|item| item.id.to_string())
}
