//! The person removes a coordinator (leads step 10c, `[LEAD-18]`; the design's
//! `leads-removal-handover` section 6 and leads section 7): one retirement, all or nothing, and no
//! message typed twice.
//!
//! 1. The ledger is asked first, read only, whether it would refuse the removal (the last
//!    coordinator, an inheritor that is none, a feature that is not its own, a landing of its
//!    still under way): a request it would refuse closes no window.
//! 2. The coordinator's record alone is held ([`Dispatcher::exclusive`]): nothing new is admitted
//!    for it, and a second removal of it waits, then is refused as one that left.
//! 3. Its window, where one is open, is looked at once more, what arrived is confirmed and what
//!    was on its way goes back to its queue, as a Switch chief does; then it closes as the
//!    engine's own. A window the host will not close refuses the removal (`window-kept`) and
//!    nothing of the removal is written.
//! 4. One ledger write does the rest (`Ledger::remove_coordinator`), which checks everything again.
//! 5. After it, the coordinator is forgotten: its record goes, so a launch of it already asked
//!    for opens nothing ([`Dispatcher::launch_still_wanted`] also asks that it is still in the
//!    project and still its first message's recipient). Its window's token went with the window.
//!    The inheritors' summaries are delivered by the passes, which open a lead's closed lane for
//!    a message due to it.

use std::rc::Rc;

use cf_base::refusal::Refusal;
use cf_ledger::{Handover, Removed};

use crate::dispatcher::Dispatcher;
use crate::runtime::caught;
use crate::seams::EngineError;

impl Dispatcher {
    /// The person removes coordinator `who` of `project` (the page's `coordinator.remove`): a
    /// lead, or the chief of a project that has a lead. `handover` names who inherits each of
    /// its features and the rest; a line left out takes the default. Answers what the ledger's
    /// write did, `who` as it left.
    pub async fn remove_coordinator(
        self: &Rc<Self>,
        project: i64,
        who: i64,
        handover: Handover,
    ) -> Result<Removed, EngineError> {
        self.known_project(project)?;
        self.seams
            .ledger
            .borrow()
            .check_removal(project, who, &handover)?;
        let record = self.record_of(who);
        let (this, held) = (Rc::clone(self), Rc::clone(&record));
        let work = async move {
            // Asked again once the coordinator's step in progress is over: a removal of it that
            // went first is refused here as one that left, and so is anything else that changed.
            this.seams
                .ledger
                .borrow()
                .check_removal(project, who, &handover)?;
            let now = this.known_project(project)?;
            let participant = now
                .participants
                .iter()
                .find(|p| p.id == who)
                .cloned()
                .ok_or_else(|| {
                    EngineError::said("no-participant", format!("no participant {who}"))
                })?;
            let pane = held.window.borrow().pane.clone();
            if let Some(pane) = pane {
                let observed = caught(this.observe(&participant, &held)).await.ok();
                if this.forgotten(&held) {
                    return Err(no_project(project));
                }
                if let Some(observed) = &observed {
                    this.copy(&participant, &held, observed)?;
                    if held.delivery.borrow().delivering.is_some() {
                        this.confirm_arrival(&held, observed)?;
                    }
                }
                // What is still on its way is held aside while the window closes, and given
                // back only once it is gone: a window the host keeps keeps it on its way, so
                // nothing is pasted into it a second time.
                let delivering = held.delivery.borrow_mut().delivering.take();
                match this.close_own(&held, &pane).await {
                    Ok(true) => {
                        if let Some(delivering) = delivering {
                            this.give_back(
                                delivering.message,
                                &format!("@{} was removed before it arrived", participant.handle),
                            )?;
                        }
                    }
                    Ok(false) => {
                        held.delivery.borrow_mut().delivering = delivering;
                        this.changed();
                        return Err(EngineError::Refused(Refusal::with_status(
                            "window-kept",
                            format!(
                                "@{}'s window would not close: close it and remove it again",
                                participant.handle
                            ),
                            409,
                        )));
                    }
                    Err(error) => {
                        held.delivery.borrow_mut().delivering = delivering;
                        return Err(error);
                    }
                }
            }
            if this.forgotten(&held) {
                return Err(no_project(project));
            }
            let removed = this
                .seams
                .ledger
                .borrow_mut()
                .remove_coordinator(project, who, &handover)?;
            Ok(removed)
        };
        let removed = self.exclusive(&record, work).await.await?;
        // The one who left is forgotten: a launch of it already asked for, waiting for this hold,
        // finds its record gone and opens nothing; a window it still had closes with it.
        self.forget(&[who]).await?;
        self.changed();
        Ok(removed)
    }
}

fn no_project(project: i64) -> EngineError {
    EngineError::said("no-project", format!("no project {project}"))
}
