//! The copies' rows, as the engine reads and writes them while it makes a copy.

use super::Ledger;
use crate::copies::{
    self, AcceptPlan, ApprovedLanding, Brought, Carried, ChangesBasis, CopyRow, CopyWords, Freed,
    Kept, Landed, LandingAttempt, LandingPlan, Look, Named, RemovePlan, RemovedCopy, Seen,
    StoppedRemove, ToLook,
};
use crate::model::LedgerError;
use cf_proto::copies::KeptCopies;
use cf_proto::ledger::TaskView;

impl Ledger {
    /// Read the feature and carried paths under the landing's owner check.
    pub fn feature_to_land(
        &self,
        project: i64,
        number: i64,
        by: &str,
    ) -> Result<ToLook, LedgerError> {
        copies::land::to_land(&self.store, project, number, by)
    }
    /// Active current owner, if one may authorize a recovered Git write.
    pub fn landing_recovery_owner(
        &self,
        project: i64,
        number: i64,
    ) -> Result<Option<String>, LedgerError> {
        copies::land::recovery_owner(&self.store, project, number)
    }
    /// An existing landing, after checking the caller currently owns the feature.
    pub fn pending_landing_for_owner(
        &self,
        project: i64,
        number: i64,
        by: &str,
    ) -> Result<Option<(CopyRow, LandingAttempt)>, LedgerError> {
        copies::land::pending_for_owner(&self.store, project, number, by)
    }
    /// The current durable landing attempt for a copy, if any.
    pub fn landing_attempt(&self, copy_id: i64) -> Result<Option<LandingAttempt>, LedgerError> {
        copies::land::attempt(&self.store, copy_id)
    }

    /// Tell the person and owner about a recovered or unresolved landing.
    pub fn tell_landing_recovery(
        &mut self,
        project: i64,
        number: i64,
        owner: &str,
        words: &str,
    ) -> Result<(), LedgerError> {
        copies::land::tell_recovery(&mut self.store, project, number, owner, words)
    }
    /// A copy's row.
    pub fn copy(&self, id: i64) -> Result<CopyRow, LedgerError> {
        copies::copy(&self.store, id)
    }

    /// Every copy of a project, oldest first.
    pub fn copies(&self, project: i64) -> Result<Vec<CopyRow>, LedgerError> {
        copies::copies(&self.store, project)
    }

    /// The copy the window of `participant` works in; none: the project's folder.
    pub fn participant_copy(&self, participant: i64) -> Result<Option<i64>, LedgerError> {
        copies::participant_copy(&self.store, participant)
    }

    /// Whether the project has a feature.
    pub fn has_feature(&self, project: i64) -> Result<bool, LedgerError> {
        copies::has_feature(&self.store, project)
    }

    /// For each need of task `number` that brought anything, its number and that commit.
    pub fn need_heads(&self, project: i64, number: i64) -> Result<Vec<(i64, String)>, LedgerError> {
        copies::need_heads(&self.store, project, number)
    }

    /// What message `message` says of the copy it is delivered into.
    pub fn copy_words(&self, message: i64) -> Result<Option<CopyWords>, LedgerError> {
        copies::copy_words(&self.store, message)
    }

    /// The folder and branch of the made feature's copy message `message` goes into.
    pub fn feature_folder_of(&self, message: i64) -> Result<Option<(String, String)>, LedgerError> {
        copies::feature_folder_of(&self.store, message)
    }

    /// Writes what that folder was read to be on for the delivery of `message`.
    pub fn note_branch(&mut self, message: i64, branch: Option<&str>) -> Result<(), LedgerError> {
        copies::note_branch(&mut self.store, message, branch)
    }

    /// Whether task `number` is under a feature whose copy is not made.
    pub fn under_an_unmade_feature(&self, project: i64, number: i64) -> Result<bool, LedgerError> {
        copies::under_an_unmade_feature(&self.store, project, number)
    }

    /// Whether copy `id` is, or starts from, a feature's copy that is not made.
    pub fn awaits_a_features_making(&self, id: i64) -> Result<bool, LedgerError> {
        copies::awaits_a_features_making(&self.store, id)
    }

    /// Writes a copy's folder, branch and base, once, before git is asked.
    pub fn copy_named(&mut self, id: i64, named: &Named) -> Result<CopyRow, LedgerError> {
        copies::copy_named(&mut self.store, id, named)
    }

    /// Records a copy made, with what was carried into it: again where its folder went.
    pub fn copy_made(&mut self, id: i64, carried: &[Carried]) -> Result<CopyRow, LedgerError> {
        copies::copy_made(&mut self.store, id, carried)
    }

    /// The rule an add holds a task's `--of` to, asked of task `number` as it stands: for a
    /// test of a task under a feature, which no add makes yet.
    #[cfg(feature = "test-support")]
    pub fn of_is_allowed(&self, project: i64, number: i64) -> Result<(), LedgerError> {
        let task = self.store.task_row(project, number)?;
        copies::require_of_in_feature(&self.store, task.id)
    }

    /// The paths carried into a copy and into every copy it started from.
    pub fn carried_paths(&self, copy: i64) -> Result<Vec<String>, LedgerError> {
        copies::carried_paths(&self.store, copy)
    }

    /// Whether task `number`'s accept has work in a copy to bring in first: then the engine
    /// accepts it ([`Ledger::begin_accept`]); else today's accept does.
    pub fn needs_bring_in(&self, project: i64, number: i64) -> Result<bool, LedgerError> {
        let task = self.store.task_row(project, number)?;
        Ok(copies::accept::work_to_bring(&self.store, &task)?.is_some())
    }

    /// Opens the accept of task `number` by `by`, marking its copy (D1a decision 24);
    /// `checked`: what the one who accepts a failed task checked.
    pub fn begin_accept(
        &mut self,
        project: i64,
        number: i64,
        by: &str,
        checked: Option<&str>,
    ) -> Result<AcceptPlan, LedgerError> {
        copies::begin_accept(&mut self.store, project, number, by, checked)
    }

    /// Ends an accept whose work is brought in: the head, the cleared mark and the accept.
    pub fn accept_brought(&mut self, brought: &Brought) -> Result<TaskView, LedgerError> {
        copies::accept_brought(&mut self.store, brought)
    }

    /// Ends an accept that brought nothing in.
    pub fn end_accept(&mut self, copy: i64) -> Result<(), LedgerError> {
        copies::end_accept(&mut self.store, copy)
    }

    /// The accepts a stop left marked.
    pub fn stopped(&self) -> Result<Vec<CopyRow>, LedgerError> {
        copies::stopped(&self.store)
    }

    /// IDs of stopped copies, without decoding their contents.
    pub fn stopped_ids(&self) -> Result<Vec<i64>, LedgerError> {
        copies::accept::stopped_ids(&self.store)
    }

    /// Tells, once, of the accept a stop left marked on `copy`, and clears the mark.
    pub fn tell_stopped(&mut self, copy: i64, seen: &Seen) -> Result<(), LedgerError> {
        copies::tell_stopped(&mut self.store, copy, seen)
    }

    /// Whether task `number` would work in a copy an accept holds: the task whose accept.
    pub fn held_by_an_accept(&self, project: i64, number: i64) -> Result<Option<i64>, LedgerError> {
        let task = self.store.task_row(project, number)?;
        copies::held_by_an_accept(&self.store, &task)
    }

    /// What a look of feature `number` by `by` reads (`cf feature look`): its owner's, at
    /// work or done, with its copy made. Read only.
    pub fn feature_to_look(
        &self,
        project: i64,
        number: i64,
        by: &str,
    ) -> Result<ToLook, LedgerError> {
        copies::land::to_look(&self.store, project, number, by)
    }

    /// Keeps the owner's look at feature `number`.
    pub fn looked(
        &mut self,
        project: i64,
        number: i64,
        by: &str,
        look: &Look,
    ) -> Result<TaskView, LedgerError> {
        copies::land::looked(&mut self.store, project, number, by, look)
    }

    /// Opens the landing of feature `number` by `by`, marking its copy; with the project's
    /// approval on and `approved` false, holds it at the gate instead.
    pub fn begin_landing(
        &mut self,
        project: i64,
        number: i64,
        by: &str,
        approved: bool,
    ) -> Result<LandingPlan, LedgerError> {
        copies::land::begin_landing(&mut self.store, project, number, by, approved)
    }

    /// Ends a landing the engine made: its row, the thread's line, the mark and look cleared.
    pub fn landed(&mut self, landed: &Landed) -> Result<TaskView, LedgerError> {
        copies::land::landed(&mut self.store, landed)
    }

    /// Ends a landing that landed nothing.
    pub fn end_landing(&mut self, copy: i64) -> Result<(), LedgerError> {
        copies::land::end_landing(&mut self.store, copy)
    }

    /// Whether message `message` is a landing held at the gate.
    pub fn is_held_landing(&self, message: i64) -> Result<bool, LedgerError> {
        copies::land::is_held_landing(&self.store, message)
    }

    /// The person approves the landing held as `message`: the project, the feature's number
    /// and its owner, for the engine to land.
    pub fn approve_landing(
        &mut self,
        message: i64,
        by: &str,
    ) -> Result<ApprovedLanding, LedgerError> {
        copies::land::approve_landing(&mut self.store, message, by)
    }

    /// Tells the owner of feature `number` what came of its landing.
    pub fn tell_landing_owner(
        &mut self,
        project: i64,
        number: i64,
        words: &str,
    ) -> Result<(), LedgerError> {
        copies::land::tell_owner(&mut self.store, project, number, words)
    }

    /// The tasks under feature `number` that are not accepted yet, by number, with their state.
    pub fn unaccepted_under(
        &self,
        project: i64,
        number: i64,
    ) -> Result<Vec<(i64, String)>, LedgerError> {
        copies::land::unaccepted_under(&self.store, project, number)
    }

    /// The project's kept copies, oldest first, from after copy `after`, 200 a page
    /// (`copies.list`): read only, no git.
    pub fn kept_copies(&self, project: i64, after: Option<i64>) -> Result<KeptCopies, LedgerError> {
        copies::remove::kept_copies(&self.store, project, after)
    }

    /// A kept copy of `project`, removed ones too.
    pub fn kept_copy(&self, project: i64, copy: i64) -> Result<Kept, LedgerError> {
        copies::remove::kept_copy(&self.store, project, copy)
    }

    /// Every refusal of the ledger's a Remove of `copy` would meet now: read only.
    pub fn remove_refusals(
        &self,
        project: i64,
        copy: i64,
    ) -> Result<Vec<LedgerError>, LedgerError> {
        copies::remove::remove_refusals(&self.store, project, copy)
    }

    /// Opens the person's Remove of `copy`, marking it: refused at the first rule that holds.
    pub fn begin_remove(&mut self, project: i64, copy: i64) -> Result<RemovePlan, LedgerError> {
        copies::remove::begin_remove(&mut self.store, project, copy)
    }

    /// Ends the Remove that marked `copy`: the row marked removed with `Some`, else the mark
    /// cleared alone.
    pub fn copy_removed(
        &mut self,
        copy: i64,
        removed: Option<&RemovedCopy>,
    ) -> Result<(), LedgerError> {
        copies::remove::copy_removed(&mut self.store, copy, removed)
    }

    /// Every participant whose window works in `copy`, departed ones too, with its handle.
    pub fn copy_windows(&self, copy: i64) -> Result<Vec<(i64, String)>, LedgerError> {
        copies::remove::copy_windows(&self.store, copy)
    }

    /// The Removes a stop left marked.
    pub fn stopped_removes(&self) -> Result<Vec<i64>, LedgerError> {
        copies::remove::stopped_removes(&self.store)
    }

    /// Settles, once, the Remove a stop left marked on `copy`, with what the start saw.
    pub fn tell_stopped_remove(
        &mut self,
        copy: i64,
        seen: StoppedRemove,
    ) -> Result<(), LedgerError> {
        copies::remove::tell_stopped_remove(&mut self.store, copy, seen)
    }

    /// The copies whose build folders wait to be freed.
    pub fn builds_to_free(&self) -> Result<Vec<CopyRow>, LedgerError> {
        copies::remove::builds_to_free(&self.store)
    }

    /// Ends the one freeing of `copy`'s build folders, whatever it came to.
    pub fn build_freed(&mut self, copy: i64, freed: &Freed) -> Result<(), LedgerError> {
        copies::remove::build_freed(&mut self.store, copy, freed)
    }

    /// What task `number`'s Changes compare (leads step 24b): read only.
    pub fn changes_basis(&self, project: i64, number: i64) -> Result<ChangesBasis, LedgerError> {
        copies::changes::basis(&self.store, project, number)
    }
}
