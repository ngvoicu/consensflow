//! The person's edit of a lead's harness, model or effort (the page's `lead.switch`; leads step
//! 11d, `[LEAD-22]`, and its hand-over since step 14, `[LEAD-25]`): the lead's front door to the
//! switch any coordinator takes ([`Dispatcher::switch_coordinator`]). Holding the lead's record,
//! its pick is checked before anything moves. Now (the default), or after its turn, with a note
//! first asking it where things stand when the person wants one; its fresh window opens with its
//! hand-over first, and it reads its earlier conversations with `cf history`. A window that will
//! not close refuses a switch now, `window-kept`, and nothing is written; one after the turn
//! waits again. A suspended project is not woken: the lead is switched at once, and its Resume
//! opens the lead with the hand-over waiting. It keeps its participant, and other coordinators
//! hear nothing (no role's news names a model).

use std::rc::Rc;

use cf_ledger::ParticipantView;

use crate::chief_switch::{SwitchTo, Switched};
use crate::dispatcher::{Dispatcher, SwitchWhen};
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
    /// The person's `lead.switch`: lead `lead` of `project` goes on, keeping its participant, in
    /// a fresh window on `to`, now or after its turn (`when`), asked first where things stand
    /// (`note`). Refused, with its window untouched: a pick ConsensFlow cannot run
    /// (`require_chief`'s words, as Switch chief's), an id that is no lead of the project
    /// (`no-lead`) or a removed lead (`lead-removed`). A pick it runs on already answers the lead
    /// as it is and moves nothing, a switch waiting for its turn included. The answer is the
    /// lead as it runs now: as it was while the switch waits.
    pub async fn switch_lead(
        self: &Rc<Self>,
        project: i64,
        lead: i64,
        to: SwitchTo,
        when: SwitchWhen,
        note: bool,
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
            // A switch now that is refused leaves the one that waited as it was.
            let earlier = held.pending_switch.borrow().clone();
            let switched = this
                .switch_coordinator(&now, &participant, &held, to, when, note)
                .await;
            let kept = |this: &Rc<Self>| {
                *held.pending_switch.borrow_mut() = earlier.clone();
                this.changed();
            };
            match switched {
                Err(failed) => {
                    kept(&this);
                    return Err(failed);
                }
                Ok(Switched::Waiting) => return Ok(participant),
                Ok(Switched::Kept) => {
                    kept(&this);
                    return Err(EngineError::said(
                        "window-kept",
                        format!("@{handle}'s window would not close: close it and switch it again"),
                    ));
                }
                Ok(Switched::Done) => {}
            }
            // One deleted while the old window was looked at or closed stopped the switch there.
            if this.forgotten(&held) {
                return Err(gone(project));
            }
            this.known_project(project)?
                .participants
                .into_iter()
                .find(|p| p.id == lead)
                .ok_or_else(|| gone(project))
        };
        self.exclusive(&record, work).await.await
    }

    /// The fresh window of a switched lead, launched once its switch is over, with its
    /// hand-over first. Read again as it runs: a window open by then, a project closed or a lead
    /// removed meanwhile opens nothing, and a note a later switch took back is no first message:
    /// that switch launches with its own, on the lead's row as it is now.
    pub(crate) async fn launch_switched(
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
