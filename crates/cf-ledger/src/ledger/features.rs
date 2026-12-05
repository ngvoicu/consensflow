//! The features' operations, as the daemon calls them.

use super::Ledger;
use crate::features::{self, ChangeBasis, FeatureChange, NewCheck, NewFeature};
use crate::model::LedgerError;
use cf_proto::ledger::{MessageView, TaskMoved, TaskView};

impl Ledger {
    /// Remove feature checks still gated from a window that did not record them.
    pub fn visible_feature_checks(
        &self,
        project: i64,
        by: &str,
        task: &mut TaskView,
    ) -> Result<(), LedgerError> {
        let viewer = self.store.participant_by_handle(project, by)?;
        features::visible_checks(&self.store, task, &viewer)
    }
    /// Record a check of a feature's commit.
    pub fn check_feature(
        &mut self,
        project: i64,
        number: i64,
        check: &NewCheck,
    ) -> Result<TaskView, LedgerError> {
        features::check_feature(&mut self.store, project, number, check)
    }

    /// Validate a check and read the feature before resolving its commit with git.
    pub fn feature_to_check(
        &self,
        project: i64,
        number: i64,
        check: &NewCheck,
    ) -> Result<TaskView, LedgerError> {
        features::feature_to_check(&self.store, project, number, check)
    }
    /// Whether [`Ledger::open_feature`] would take `feature`: asked before anything is
    /// made for it.
    pub fn check_new_feature(&self, project: i64, feature: &NewFeature) -> Result<(), LedgerError> {
        features::require_openable(&self.store, project, feature).map(drop)
    }

    /// Opens a feature (`cf feature open`): its task, its row, and its copy's row where the
    /// project can have one.
    pub fn open_feature(
        &mut self,
        project: i64,
        feature: &NewFeature,
    ) -> Result<TaskView, LedgerError> {
        features::open_feature(&mut self.store, project, feature)
    }

    /// The copy of feature `number` that is not made yet, and its owner's handle.
    pub fn unmade_feature_copy(
        &self,
        project: i64,
        number: i64,
    ) -> Result<Option<(i64, String)>, LedgerError> {
        features::unmade_copy(&self.store, project, number)
    }

    /// A feature its owner opened whose copy could not be made after it was written: it
    /// fails, `reason` on its thread, and its row and its copy's stay, naming what git made.
    /// Nobody is told: the command that opened it answers with the failure.
    pub fn fail_unmade_feature(
        &mut self,
        project: i64,
        number: i64,
        reason: &str,
    ) -> Result<TaskView, LedgerError> {
        crate::tasks::fail_task(&mut self.store, project, number, reason)
    }

    /// What feature `number`'s change is counted from, where it has a made copy.
    pub fn feature_change_basis(
        &self,
        project: i64,
        number: i64,
    ) -> Result<Option<ChangeBasis>, LedgerError> {
        features::change_basis(&self.store, project, number)
    }

    /// [`Ledger::record_result_by`] of a feature, with what git counted of its change.
    pub fn record_feature_result_by(
        &mut self,
        project: i64,
        number: i64,
        by: i64,
        body: &str,
        change: Option<&FeatureChange>,
    ) -> Result<TaskMoved, LedgerError> {
        crate::tasks::record_feature_result_by(&mut self.store, project, number, by, body, change)
    }

    /// The paths the standing making of feature `number`'s copy carried into it; none
    /// where it has no copy.
    pub fn feature_carried(&self, project: i64, number: i64) -> Result<Vec<String>, LedgerError> {
        features::carried(&self.store, project, number)
    }

    /// Notes a decision on a feature's thread (`cf feature decide`), delivered to nobody.
    pub fn decide_on_feature(
        &mut self,
        project: i64,
        number: i64,
        by: &str,
        words: &str,
    ) -> Result<MessageView, LedgerError> {
        features::decide_on_feature(&mut self.store, project, number, by, words)
    }
}
