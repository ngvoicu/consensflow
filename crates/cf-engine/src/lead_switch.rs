//! The person's edit of a lead's harness, model or effort (leads step 11d, `[LEAD-22]`; the
//! page's `lead.switch`): the lead starts afresh. Holding the lead's record, its pick is checked
//! before anything moves; its window is looked at once more, what it was receiving settled, and
//! closed as the engine's own; one ledger write ends its conversation, runs it on the pick and
//! queues one note of where its work is; and in an open project its fresh window opens with that
//! note first. A window that will not close refuses the switch, `window-kept`, and nothing is
//! written. A suspended project is not woken: its Resume opens the lead, and the note waits.
//!
//! Switch chief is the chief's own and is not used here: a lead has no hand-over (a later step),
//! keeps its participant, and other coordinators hear nothing (no role's news names a model).

use std::rc::Rc;

use cf_ledger::{LeadSwitch, ParticipantView};

use crate::chief_switch::SwitchTo;
use crate::dispatcher::Dispatcher;
use crate::runtime::caught;
use crate::seams::EngineError;

/// Whether `to` is what `lead` runs on now, with nothing in its row asking for an edit: the
/// ledger writes nothing for it, so its window is not touched either. A window that last ran on
/// another model than its own (`ran_on`) does not run on its own: switched back to it, it starts
/// afresh on it.
fn runs_on(lead: &ParticipantView, to: &SwitchTo) -> bool {
    lead.harness.as_deref() == Some(to.harness.as_str())
        && lead.model.as_deref() == Some(to.model.as_str())
        && lead.ran_on.is_none()
        && lead.effort == to.effort
        && !lead.needs_edit
        && lead.gone_model.is_none()
}

impl Dispatcher {
    /// The person's `lead.switch`: lead `lead` of `project` goes on afresh on `to`, keeping its
    /// participant. Refused, with its window untouched: a pick ConsensFlow cannot run
    /// (`require_chief`'s words, as Switch chief's), an id that is no lead of the project
    /// (`no-lead`) or a removed lead (`lead-removed`). A pick it runs on already answers the lead
    /// as it is and moves nothing.
    pub async fn switch_lead(
        self: &Rc<Self>,
        project: i64,
        lead: i64,
        to: SwitchTo,
    ) -> Result<ParticipantView, EngineError> {
        self.require_chief(&to.harness, Some(&to.model))?;
        self.known_project(project)?;
        self.seams
            .ledger
            .borrow()
            .require_present_lead(project, lead)?;
        let record = self.record_of(lead);
        let (this, held) = (Rc::clone(self), Rc::clone(&record));
        let work = async move {
            // Asked again of the project as it is once the lead's step in progress is over.
            let now = this.known_project(project)?;
            let handle = this
                .seams
                .ledger
                .borrow()
                .require_present_lead(project, lead)?;
            let participant = now
                .participants
                .iter()
                .find(|p| p.id == lead)
                .cloned()
                .ok_or_else(|| {
                    EngineError::said("no-lead", format!("no lead {lead} in this project"))
                })?;
            if runs_on(&participant, &to) {
                return Ok(participant);
            }
            let pane = held.window.borrow().pane.clone();
            if let Some(pane) = pane {
                // One last look: its words become history, and a delivery whose header shows
                // there arrived.
                let observed = caught(this.observe(&participant, &held)).await.ok();
                if this.forgotten(&held) {
                    return Err(gone(project));
                }
                if let Some(observed) = &observed {
                    this.copy(&participant, &held, observed)?;
                    if held.delivery.borrow().delivering.is_some() {
                        this.confirm_arrival(&held, observed)?;
                    }
                }
                // Held aside while the window closes, so its exit settles none of it: given
                // back once the window went, the window's again where it stays.
                let delivering = held.delivery.borrow_mut().delivering.take();
                let closed = Box::pin(this.close_own(&held, &pane)).await;
                if !matches!(closed, Ok(true)) {
                    // Kept, or its close failed: what was on its way is the window's again.
                    held.delivery.borrow_mut().delivering = delivering;
                    this.changed();
                    closed?;
                    return Err(EngineError::said(
                        "window-kept",
                        format!("@{handle}'s window would not close: close it and switch it again"),
                    ));
                }
                if let Some(delivering) = delivering {
                    this.give_back(
                        delivering.message,
                        &format!("@{handle} was switched before it arrived"),
                    )?;
                }
            }
            if this.forgotten(&held) {
                return Err(gone(project));
            }
            let switched = this.seams.ledger.borrow_mut().switch_lead(
                project,
                lead,
                &LeadSwitch {
                    harness: to.harness,
                    model: to.model,
                    effort: to.effort,
                    model_name: to.model_name,
                },
            )?;
            // What the window and its old pick left in the record goes with them.
            held.quota.borrow_mut().reported = None;
            *held.copied.borrow_mut() = None;
            {
                let mut window = held.window.borrow_mut();
                window.interrupted = None;
                window.relaunch = None;
                window.gone = None;
            }
            held.delivery.borrow_mut().held = None;
            this.changed();
            let current = this.known_project(project)?;
            if current.state != "open" {
                return Ok(switched.lead);
            }
            // Launched as a reopen the person asked for is: kept until its window is seen up.
            held.window.borrow_mut().asked_open = true;
            let note = switched.note.as_ref().map(|note| note.id);
            let (again, launching) = (Rc::clone(&this), Rc::clone(&held));
            this.act(&held, async move {
                again.launch_switched(&launching, project, lead, note).await
            })
            .await;
            Ok(switched.lead)
        };
        self.exclusive(&record, work).await.await
    }

    /// The fresh window of a switched lead, launched once its switch is over, with the switch's
    /// note first. Read again as it runs: a window open by then, a project closed or a lead
    /// removed meanwhile opens nothing, and a note a later switch took back is no first message:
    /// that switch launches with its own, on the lead's row as it is now.
    async fn launch_switched(
        self: &Rc<Self>,
        record: &Rc<crate::record::Record>,
        project: i64,
        lead: i64,
        note: Option<i64>,
    ) -> Result<(), EngineError> {
        if record.window.borrow().pane.is_some() || self.forgotten(record) {
            return Ok(());
        }
        let Some(current) = self.project_of(lead)? else {
            return Ok(());
        };
        if current.id != project || current.state != "open" {
            return Ok(());
        }
        let Some(moved) = current
            .participants
            .iter()
            .find(|p| p.id == lead && p.left_at.is_none())
            .cloned()
        else {
            return Ok(());
        };
        let first = match note {
            Some(note) => self.seams.ledger.borrow().message(note)?,
            None => None,
        };
        if note.is_some() && first.as_ref().is_none_or(|first| first.state != "queued") {
            return Ok(());
        }
        self.launch(record, &current, &moved, first).await
    }
}

fn gone(project: i64) -> EngineError {
    EngineError::said("no-project", format!("no project {project}"))
}
