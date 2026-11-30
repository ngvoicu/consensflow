//! The copies' rows, as the engine reads and writes them while it makes a copy.

use super::Ledger;
use crate::copies::{self, Carried, CopyDelivery, CopyRow, Named};
use crate::model::LedgerError;

impl Ledger {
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

    /// What the delivery of message `message` is to say of a copy, where it is the first
    /// into it.
    pub fn first_delivery_into_a_copy(
        &self,
        message: i64,
    ) -> Result<Option<CopyDelivery>, LedgerError> {
        copies::first_delivery(&self.store, message)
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
}
