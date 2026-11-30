//! The features' operations, as the daemon calls them.

use super::Ledger;
use crate::features::{self, NewFeature};
use crate::model::LedgerError;
use cf_proto::ledger::{MessageView, TaskView};

impl Ledger {
    /// Opens a feature (`cf feature open`): its task, its row, and its copy's row where the
    /// project can have one.
    pub fn open_feature(
        &mut self,
        project: i64,
        feature: &NewFeature,
    ) -> Result<TaskView, LedgerError> {
        features::open_feature(&mut self.store, project, feature)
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
