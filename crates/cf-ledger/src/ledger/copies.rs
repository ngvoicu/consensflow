//! The copies' rows, as the engine reads and writes them while it makes a copy.

use super::Ledger;
use crate::copies::{self, Carried, CopyRow, CopyWords, Named};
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
}
