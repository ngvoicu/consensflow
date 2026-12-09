//! The person's switch of a coordinator to another harness, model or effort: the chief's
//! Switch chief, and a lead's `lead.switch` (leads step 14), one core for any coordinator, each
//! by its participant's id. Now, or after the coordinator's turn, with a note first asking it
//! where things stand when the person wants one. It takes a last look and copy, closes the old
//! window as the engine's own (what was on its way given back once it went), switches the
//! coordinator in the ledger and launches the new window with the hand-over. It also picks a
//! chief's first message, and owns the record's pending switch. A switch after the turn waits
//! for a turn that leaves no background agents pending, since closing the window ends them; a
//! switch now, and a coordinator out of quota, go at once.

use std::rc::Rc;

use cf_base::refusal::Refusal;
use cf_harness::contract::Observed;
use cf_harness::records::Role;
use cf_ledger::{
    ChiefSwitch, ConversationView, MessageView, ParticipantView, ProjectView, LEAD_SWITCH_ASKED,
    SWITCH_ASKED,
};
use serde_json::Value;

use crate::dispatcher::{Dispatcher, SwitchWhen};
use crate::handoff::{
    handoff_text, history_pages_for, is_handoff, last_words, lead_handoff_head, may_read, Handoff,
    LeadHandoff, Reader,
};
use crate::pacing::Pace;
use crate::record::Record;
use crate::runtime::caught;
use crate::seams::EngineError;
use cf_proto::ledger::SwitchedFrom;

/// What a coordinator is switched to: a harness, and the model of it the person picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwitchTo {
    pub harness: String,
    pub model: String,
    /// The effort the coordinator runs its model at; none for its harness's own.
    pub effort: Option<String>,
    /// What the harness's list calls the model, its id (Devin's `swe-2` for the `swe-2-high` its
    /// launch is given), which the coordinator's card says; none where the list was never read.
    pub model_name: Option<String>,
}

/// A switch waiting for the end of the coordinator's turn: whether the person wanted it asked
/// where things stand first, and the note that asks it, once [`Dispatcher::await_switch`]
/// wrote it to paste it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingSwitch {
    pub(crate) to: SwitchTo,
    pub(crate) ask: bool,
    pub(crate) note: Option<i64>,
}

/// What the core of a switch did: it waits for the turn, it went, or the old window would not
/// close (the switch waits in the record, as one after the turn does).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Switched {
    Waiting,
    Done,
    Kept,
}

/// How a coordinator is named in what a switch writes of it: "the chief", or a lead's handle.
fn named(who: &ParticipantView) -> String {
    if who.seat().is_chief() {
        "the chief".to_owned()
    } else {
        format!("@{}", who.handle)
    }
}

impl Dispatcher {
    /// A chief's first message. A handoff still on its way goes first: the
    /// window it was written for never came up, or closed before showing
    /// it. A chief that starts fresh with earlier conversations behind it
    /// (the human switched it) gets a handoff. Either way, what was queued
    /// for it waits for its next turn.
    pub(crate) fn chief_first(
        &self,
        project: &ProjectView,
        chief: &ParticipantView,
        conversation: Option<&ConversationView>,
        message: Option<MessageView>,
    ) -> Result<Option<MessageView>, EngineError> {
        let pending = self.seams.ledger.borrow().pending(chief.id)?;
        if let Some(handoff) = pending
            .into_iter()
            .find(|pending| is_handoff(pending) && pending.state == "queued")
        {
            return Ok(Some(handoff));
        }
        if conversation.is_none() {
            return Ok(self.handoff(project, chief)?.or(message));
        }
        Ok(message)
    }

    /// The hand-over a coordinator that starts fresh is given, written for it and queued: what
    /// it takes over, the person's last words, and how many pages its `cf history` has. Built
    /// from the ledger alone, by its participant's id, so it needs no turn of the old window's.
    /// The chief's is none for a project's first chief; a lead's is always written, the work it
    /// keeps named after its opening.
    pub(crate) fn handoff(
        &self,
        project: &ProjectView,
        who: &ParticipantView,
    ) -> Result<Option<MessageView>, EngineError> {
        let history = self
            .seams
            .ledger
            .borrow()
            .coordinator_history(project.id, who.id)?;
        let reader = Reader::of(who);
        // A chief with no earlier words is given no hand-over; a lead's is written with its
        // switch whatever it said.
        if reader == Reader::Chief
            && history
                .iter()
                .all(|conversation| conversation.items.is_empty())
        {
            return Ok(None);
        }
        let switched = self
            .seams
            .ledger
            .borrow()
            .last_switch_of(project.id, who.id)?;
        let from = switched.as_ref().map_or_else(
            || SwitchedFrom {
                harness: history.last().map_or_else(
                    || who.harness.clone().unwrap_or_default(),
                    |latest| latest.conversation.harness.clone(),
                ),
                model: None,
            },
            |switched| switched.from.clone(),
        );
        // The page count is cf history's: a line names only messages its reader may read.
        let ledger = &self.seams.ledger;
        let message = |id: i64| -> Result<Option<MessageView>, Refusal> {
            let found = ledger
                .borrow()
                .message(id)
                .map_err(|error| EngineError::Ledger(error).refusal())?;
            Ok(found.filter(|found| may_read(found, who)))
        };
        let last = last_words(&history);
        // The pages are as long as the coordinator's own `cf` makes the commands they name.
        let pages = history_pages_for(reader, &history, &message, &self.seams.roles.cf(who))?;
        let cut = switched.as_ref().is_some_and(|switched| switched.cut);
        if reader == Reader::Lead {
            let head = lead_handoff_head(&LeadHandoff {
                from: &from,
                to: who,
                last: last.as_ref(),
                cut,
                pages,
            });
            let handover = self
                .seams
                .ledger
                .borrow_mut()
                .lead_handover(project.id, who.id, &head)?;
            return Ok(Some(handover));
        }
        let open = self
            .seams
            .ledger
            .borrow()
            .coordinator_open_work(project.id, who.id)?;
        let body = handoff_text(&Handoff {
            from: &from,
            to: who,
            open: &open,
            last: last.as_ref(),
            cut,
            pages,
        });
        let note = self
            .seams
            .ledger
            .borrow_mut()
            .seat_note(project.id, who.id, &body)?;
        Ok(Some(note))
    }

    /// A switch the person asked for after the coordinator's turn, with a note that first asks
    /// it where things stand when they want one: it waits in the record
    /// ([`Dispatcher::await_switch`]), which writes the note only when it pastes it.
    pub(crate) fn after_turn(
        &self,
        record: &Record,
        to: SwitchTo,
        ask: bool,
    ) -> Result<(), EngineError> {
        // A switch asked again replaces the one waiting. Its note is written only
        // as it is pasted, so there is most often none yet; one written that still
        // waits for the window to be ready to take its paste names the old switch,
        // and is cancelled.
        let replaced = record
            .pending_switch
            .borrow()
            .as_ref()
            .and_then(|pending| pending.note);
        if let Some(replaced) = replaced {
            let waiting = self.seams.ledger.borrow().message(replaced)?;
            if waiting.is_some_and(|waiting| waiting.state == "queued") {
                self.seams
                    .ledger
                    .borrow_mut()
                    .cancel_message(replaced, "the human asked for the switch again")?;
            }
        }
        *record.pending_switch.borrow_mut() = Some(PendingSwitch {
            to,
            ask,
            note: None,
        });
        self.changed();
        Ok(())
    }

    /// The note that asks coordinator `who` where things stand before the switch to `to`, to it
    /// by its id.
    fn ask_where_things_stand(
        &self,
        project: i64,
        who: &ParticipantView,
        to: &SwitchTo,
    ) -> Result<MessageView, EngineError> {
        // Opened with the ledger's words: a meeting with the chief holds no such note, and a
        // removal takes one back.
        let body = if who.seat().is_chief() {
            format!(
                "{SWITCH_ASKED} {} ({}) once you answer. Write down where things stand, for the chief after you: what you and the human decided, what you promised, what you were about to do, and what is unresolved. Do not start anything new.",
                to.harness, to.model
            )
        } else {
            format!(
                "{LEAD_SWITCH_ASKED} {} ({}) once you answer. Write down where things stand, for your next window: what you and the person decided, what you promised, what you were about to do, and what is unresolved. Do not start anything new.",
                to.harness, to.model
            )
        };
        Ok(self
            .seams
            .ledger
            .borrow_mut()
            .seat_note(project, who.id, &body)?)
    }

    /// A switch the person asked for after the coordinator's turn: once the turn is over (and
    /// the note asking where things stand came and was answered, when they asked for one), and
    /// has left no background agents pending, the coordinator goes. Until then nothing else is
    /// delivered to it, so its turn can end.
    ///
    /// The note that asks where things stand is written here, with the window at rest, and
    /// handed to its paste in the same step (T-351): queued during the turn, a `cf inbox read`
    /// there would have received it, and the switch, which waits for an answer after the note's
    /// paste, would have gone at once. So the note is not on the board while the turn goes on,
    /// and shows from its paste. It goes as any queued message goes at rest: once the window
    /// has rested for the settle, with a fresh look just before its paste
    /// ([`Dispatcher::paced`]). What is left: a paste that waits (for the settle, or for the
    /// window to be ready) leaves the note queued meanwhile, and a turn the person starts in
    /// that time could read it so.
    ///
    /// A switch closes the window, and the agents a turn left running end with it, so it waits
    /// for a turn that leaves none. That is the switch's own condition, not a wait for messages:
    /// they go in between turns, the note among them. What the turn left is the reading's word,
    /// the one the hold of a worker's result reads ([`Observed::agents_pending`]).
    pub(crate) async fn await_switch(
        self: &Rc<Self>,
        project: &ProjectView,
        who: &ParticipantView,
        record: &Rc<Record>,
        observed: &Observed,
        idle: bool,
    ) -> Result<(), EngineError> {
        // A closed project's switch waits for the Resume: its window is given nothing
        // meanwhile, the note that asks for the handoff among it (both reviews of
        // 2026-10-16, round 3).
        if !idle || project.state != "open" {
            return Ok(());
        }
        let Some(pending) = record.pending_switch.borrow().clone() else {
            return Ok(());
        };
        let asked = match pending.note {
            Some(note) => self.seams.ledger.borrow().message(note)?,
            None if pending.ask => {
                let written = self.ask_where_things_stand(project.id, who, &pending.to)?;
                if let Some(pending) = record.pending_switch.borrow_mut().as_mut() {
                    pending.note = Some(written.id);
                }
                Some(written)
            }
            None => None,
        };
        if let Some(asked) = asked {
            if asked.state == "queued" {
                // Typed in only once the window has rested long enough, as any message is
                // (`pacing`); the paste's own last look then reads it again.
                match self.paced(record, &asked).await? {
                    Pace::Go => {}
                    Pace::Wait(why) => return self.held_once(record, asked.id, &why).await,
                    Pace::Gone => return Ok(()),
                }
                let (this, held) = (Rc::clone(self), Rc::clone(record));
                self.act(record, async move { this.deliver(&held, asked).await })
                    .await;
                return Ok(());
            }
            if asked.state == "delivered" {
                let shown = asked.receipt.get("item").and_then(Value::as_str);
                let items = observed.items();
                let at = items
                    .iter()
                    .position(|item| shown.is_some_and(|shown| &*item.id == shown));
                let answered = at.is_some_and(|at| {
                    items[at + 1..]
                        .iter()
                        .any(|item| item.role == Role::Assistant && item.complete)
                });
                if !answered {
                    return Ok(());
                }
            }
        }
        // A window that takes words after an interrupt while agents run is not settled: its
        // interrupted turn counts none of them, and the close would end them.
        if !observed.settled {
            return Ok(());
        }
        if observed.agents_pending() {
            return Ok(());
        }
        self.perform_switch(project, who, record, pending.to).await
    }

    /// The core of a switch, the chief's or a lead's, run holding the coordinator's turn
    /// (`exclusive`): in an open project, a window that is up and not out of quota, asked to
    /// wait for its turn or to be asked first, waits ([`Dispatcher::after_turn`]); anything else
    /// goes now ([`Dispatcher::perform_switch`]), and is kept where the old window would not
    /// close.
    pub(crate) async fn switch_coordinator(
        self: &Rc<Self>,
        project: &ProjectView,
        who: &ParticipantView,
        record: &Rc<Record>,
        to: SwitchTo,
        when: SwitchWhen,
        note: bool,
    ) -> Result<Switched, EngineError> {
        let open = record.window.borrow().pane.is_some();
        if project.state == "open"
            && open
            && !self.is_out(who)
            && (when == SwitchWhen::Turn || note)
        {
            self.after_turn(record, to, note)?;
            return Ok(Switched::Waiting);
        }
        // On the heap, as the dispatcher's other big steps are: inline it took the
        // switch's future past its budget (3.0.6-alpha.3's integration B, T-664).
        Box::pin(self.perform_switch(project, who, record, to)).await?;
        if record.pending_switch.borrow().is_some() {
            return Ok(Switched::Kept);
        }
        Ok(Switched::Done)
    }

    /// The switch itself, holding the coordinator's turn: one last look at the old window (its
    /// words become history; a delivery whose header shows there arrived), the window closes
    /// without suspending the project, and only once it went is what it was still receiving
    /// given back to the queue with its attempt; the ledger moves the coordinator, and the new
    /// window opens with the hand-over (a lead's is written here, in any project state). A
    /// window that would not close keeps what was on its way, and the switch waits for its
    /// next turn. A project deleted on the way (its coordinator forgotten) stops it there: its
    /// rows are gone, so there is no delivery to confirm and no coordinator to move, and its
    /// old window closes with the record.
    pub(crate) async fn perform_switch(
        self: &Rc<Self>,
        project: &ProjectView,
        who: &ParticipantView,
        record: &Rc<Record>,
        to: SwitchTo,
    ) -> Result<(), EngineError> {
        let taken = record.pending_switch.borrow_mut().take();
        let ask = taken.as_ref().is_some_and(|pending| pending.ask);
        let asked = taken.and_then(|pending| pending.note);
        let mut cut = false;
        let pane = record.window.borrow().pane.clone();
        if let Some(pane) = pane {
            // `windows.observe` is an `async` function, and `.catch(() =>
            // null)` made a promise of its own to wait on.
            let observed = caught(self.observe(who, record)).await.ok();
            if self.forgotten(record) {
                return Ok(());
            }
            if let Some(observed) = &observed {
                self.copy(who, record, observed)?;
                if record.delivery.borrow().delivering.is_some() {
                    self.confirm_arrival(record, observed)?;
                }
                cut = !observed.settled;
            }
            // Held aside while the window closes, so its exit settles none of it: given back
            // once the window went, the window's again where it stays.
            let delivering = record.delivery.borrow_mut().delivering.take();
            match Box::pin(self.close_own(record, &pane)).await {
                Ok(true) => {
                    if let Some(delivering) = delivering {
                        self.give_back(
                            delivering.message,
                            &format!("{} was switched before it arrived", named(who)),
                        )?;
                    }
                }
                Ok(false) => {
                    // The old window would not close: the switch waits, as one asked for
                    // after a turn does, and the coordinator's next step tries it again.
                    record.delivery.borrow_mut().delivering = delivering;
                    *record.pending_switch.borrow_mut() = Some(PendingSwitch {
                        to,
                        ask,
                        note: asked,
                    });
                    self.changed();
                    return Ok(());
                }
                Err(failed) => {
                    record.delivery.borrow_mut().delivering = delivering;
                    self.changed();
                    return Err(failed);
                }
            }
        }
        if self.forgotten(record) {
            return Ok(());
        }
        // A hand-over still on its way is an earlier switch's: this one writes its own. The
        // note asking the old window where things stand was for it alone, however the switch
        // came (now, or the coordinator out of quota).
        let pending = self.seams.ledger.borrow().pending(who.id)?;
        for message in pending {
            if is_handoff(&message) {
                self.seams
                    .ledger
                    .borrow_mut()
                    .cancel_message(message.id, &format!("{} was switched again", named(who)))?;
            } else if Some(message.id) == asked {
                self.seams.ledger.borrow_mut().cancel_message(
                    message.id,
                    &format!("{} was switched before it came", named(who)),
                )?;
            }
        }
        let moved = self.seams.ledger.borrow_mut().switch_coordinator(
            project.id,
            who.id,
            &ChiefSwitch {
                harness: to.harness,
                model: to.model,
                effort: to.effort,
                model_name: to.model_name,
                cut,
            },
        )?;
        // A lead's hand-over is written with its switch, in any project state: a Resume then
        // finds it queued, and writes no note of a turn cut in the conversation that ended.
        let handover = if who.seat().is_chief() {
            None
        } else {
            match moved.participants.iter().find(|p| p.id == who.id) {
                Some(moved_now) => self.handoff(&moved, moved_now)?,
                None => None,
            }
        };
        {
            let mut quota = record.quota.borrow_mut();
            quota.reported = None;
        }
        *record.copied.borrow_mut() = None;
        {
            let mut window = record.window.borrow_mut();
            window.interrupted = None;
            window.relaunch = None;
            window.gone = None;
        }
        record.delivery.borrow_mut().held = None;
        self.changed();
        let current = self.known_project(project.id)?;
        if current.state != "open" {
            return Ok(());
        }
        let Some(moved) = current
            .participants
            .iter()
            .find(|participant| participant.id == who.id && participant.left_at.is_none())
            .cloned()
        else {
            return Ok(());
        };
        if !moved.seat().is_chief() {
            // Launched as a reopen the person asked for is: kept until its window is seen up.
            record.window.borrow_mut().asked_open = true;
            let first = handover.map(|handover| handover.id);
            let (this, held) = (Rc::clone(self), Rc::clone(record));
            let (project, lead) = (project.id, who.id);
            self.act(record, async move {
                this.launch_switched(&held, project, lead, first).await
            })
            .await;
            return Ok(());
        }
        let (this, held) = (Rc::clone(self), Rc::clone(record));
        self.act(record, async move {
            this.launch(&held, &current, &moved, None).await
        })
        .await;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
