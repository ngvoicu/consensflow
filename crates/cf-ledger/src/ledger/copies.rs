//! The copies' rows, as the engine reads and writes them while it makes a copy.

use super::Ledger;
use crate::copies::{self, Carried, CopyRow, Named};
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

    /// Writes a copy's folder, branch and base, once, before git is asked.
    pub fn copy_named(&mut self, id: i64, named: &Named) -> Result<CopyRow, LedgerError> {
        copies::copy_named(&mut self.store, id, named)
    }

    /// Records a copy made, with what was carried into it: again where its folder went.
    pub fn copy_made(&mut self, id: i64, carried: &[Carried]) -> Result<CopyRow, LedgerError> {
        copies::copy_made(&mut self.store, id, carried)
    }

    /// The paths carried into a copy and into every copy it started from.
    pub fn carried_paths(&self, copy: i64) -> Result<Vec<String>, LedgerError> {
        copies::carried_paths(&self.store, copy)
    }
}
