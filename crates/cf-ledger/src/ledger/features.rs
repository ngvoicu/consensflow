//! The features' operations, as the daemon calls them.

use super::Ledger;
use crate::features::{self, NewCheck, NewFeature};
use crate::model::LedgerError;
use cf_proto::ledger::{MessageView, TaskMoved, TaskThread, TaskView};

impl Ledger {
    /// Remove feature checks still gated for a window without a passed copy.
    pub fn visible_feature_checks(
        &self,
        project: i64,
        by: &str,
        task: &mut TaskView,
    ) -> Result<(), LedgerError> {
        let viewer = self.store.participant_by_handle(project, by)?;
        features::visible_checks(&self.store, task, &viewer)
    }
    /// Hide gated messages and sibling copies of checks still held at the gate.
    pub fn visible_feature_messages(
        &self,
        project: i64,
        by: &str,
        thread: &mut TaskThread,
    ) -> Result<(), LedgerError> {
        let viewer = self.store.participant_by_handle(project, by)?;
        let human = viewer.seat() == cf_proto::seat::Seat::Human;
        let mut hidden = std::collections::HashSet::new();
        let mut privileged = std::collections::HashSet::new();
        let mut query = self.store.db.prepare(
            "SELECT m.id, c.recorded_by_id, m.recipient_id, m.state, EXISTS (SELECT 1 FROM feature_check_delivery x JOIN message held ON held.id = x.message_id WHERE x.check_id = c.id AND held.state = 'gated') FROM feature_check_delivery d JOIN feature_check c ON c.id = d.check_id JOIN message m ON m.id = d.message_id WHERE c.feature_id = ?"
        )?;
        let rows = query.query_map([thread.task.id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, bool>(4)?,
            ))
        })?;
        for row in rows {
            let (id, recorder, recipient, state, gated) = row?;
            if human || recorder == viewer.id {
                privileged.insert(id);
            } else if gated && (recipient != viewer.id || state == "gated") {
                hidden.insert(id);
            }
        }
        thread.messages.retain(|message| {
            !hidden.contains(&message.id)
                && (message.state != "gated" || privileged.contains(&message.id))
        });
        Ok(())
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

    /// Opens a feature (`cf feature open`): its task and its row.
    pub fn open_feature(
        &mut self,
        project: i64,
        feature: &NewFeature,
    ) -> Result<TaskView, LedgerError> {
        features::open_feature(&mut self.store, project, feature)
    }

    /// [`Ledger::record_result_by`] of a feature, whose result goes to its overseer.
    pub fn record_feature_result_by(
        &mut self,
        project: i64,
        number: i64,
        by: i64,
        body: &str,
    ) -> Result<TaskMoved, LedgerError> {
        crate::tasks::record_feature_result_by(&mut self.store, project, number, by, body)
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
