//! A feature's copy as `cf feature open` and the chief's `--lead` need it: whether the project
//! can have one at all, said before anything is written.

use super::make::Making;
use crate::dispatcher::Dispatcher;
use crate::seams::EngineError;

impl Dispatcher {
    /// Why project `project` can have no copy, as a feature's record says it ("the project's
    /// folder is no git repository's root"); none where it can have one.
    pub async fn copies_because(&self, project: i64) -> Result<Option<String>, EngineError> {
        let project = self.known_project(project)?;
        let Err(failed) = Making::new(self, &project).can_have_copies().await else {
            return Ok(None);
        };
        self.seams.log.warn(&format!(
            "no copies for project {}: {}",
            project.id, failed.said
        ));
        Ok(Some(failed.why.words()))
    }
}
