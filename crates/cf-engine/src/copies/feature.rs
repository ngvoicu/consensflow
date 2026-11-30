//! A feature's copy as `cf feature open` and the chief's `--lead` need it: whether the project
//! can have one at all, said before anything is written, and the copy made at the opening, or
//! before a handed feature's brief is given.

use cf_base::refusal::Refusal;
use cf_ledger::{MessageView, NewFeature, ParticipantView, ProjectView, TaskView};

use super::make::Making;
use super::{CopyFailure, Unready};
use crate::dispatcher::Dispatcher;
use crate::seams::EngineError;
use crate::startup::{Stage, Startup, Why};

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

    /// `cf feature open`: opens `feature`, and makes its copy before it answers. What can
    /// be known before anything is written refuses it with nothing written. A making that
    /// fails after (a carry that fails part-way) fails the feature: its row stays, its
    /// copy's with the folder and branch git made, for a Remove to find.
    pub async fn open_feature(
        &self,
        project: i64,
        feature: NewFeature,
    ) -> Result<TaskView, EngineError> {
        let project = self.known_project(project)?;
        if feature.no_copy_because.is_none() {
            // Where its copies would go, made and found outside the project.
            if let Err(failed) = self.copies_folder_made(&project).await {
                self.seams.log.warn(&format!("no feature: {}", failed.said));
                return Err(copy_refused(format!(
                    "no feature was opened: {}",
                    copy_words(failed.why)
                )));
            }
        }
        let task = self
            .seams
            .ledger
            .borrow_mut()
            .open_feature(project.id, &feature)?;
        self.changed();
        if let Err(why) = self.ready_feature_copy(&project, task.number).await? {
            let reason = copy_words(why);
            self.seams
                .ledger
                .borrow_mut()
                .fail_unmade_feature(project.id, task.number, &reason)?;
            self.changed();
            return Err(copy_refused(format!(
                "T-{} is on the board as failed: {reason}",
                task.number
            )));
        }
        let made = self
            .seams
            .ledger
            .borrow()
            .task(project.id, task.number)?
            .map(|thread| thread.task);
        made.ok_or_else(|| EngineError::said("unknown-task", format!("no task T-{}", task.number)))
    }

    /// Whether `message`, the next for `participant`'s window, may go: a handed feature's
    /// brief waits for its copy, made here, and where it can't be the feature fails and the
    /// brief is never given. Every other message goes as it did.
    pub(crate) async fn ready_for_feature(
        &self,
        participant: &ParticipantView,
        message: &MessageView,
    ) -> Result<bool, EngineError> {
        let Some(number) = message
            .task_number
            .filter(|_| message.kind == "task" && participant.seat().coordinates())
        else {
            return Ok(true);
        };
        let project = self.known_project(message.project_id)?;
        let owner = self
            .seams
            .ledger
            .borrow()
            .unmade_feature_copy(project.id, number)?;
        if owner.is_none_or(|(_, owner)| owner != participant.handle) {
            return Ok(true);
        }
        if let Err(why) = self.ready_feature_copy(&project, number).await? {
            self.seams.ledger.borrow_mut().give_up_task_for_cause(
                project.id,
                number,
                &copy_words(why),
                "",
            )?;
            self.changed();
            return Ok(false);
        }
        self.changed();
        // The making waited: the brief may be withdrawn by now.
        let now = self.seams.ledger.borrow().message(message.id)?;
        Ok(now.is_some_and(|message| message.state == "queued"))
    }

    /// Makes the copy of feature `number`, if it has one that is not made, taking the
    /// project's turn; why not, where it can't be.
    async fn ready_feature_copy(
        &self,
        project: &ProjectView,
        number: i64,
    ) -> Result<Result<(), CopyFailure>, EngineError> {
        let turn = self.copies.turn(project.id);
        let _taken = turn.lock().await;
        let unmade = self
            .seams
            .ledger
            .borrow()
            .unmade_feature_copy(project.id, number)?;
        let Some((copy, _)) = unmade else {
            return Ok(Ok(()));
        };
        match Making::new(self, project).ready(copy, Some(number)).await {
            Ok(_) => Ok(Ok(())),
            Err(Unready::Copy(failed)) => {
                self.seams.log.warn(&format!(
                    "T-{number}'s copy could not be made: {}",
                    failed.said
                ));
                Ok(Err(failed.why))
            }
            Err(Unready::Engine(cause)) => Err(cause),
        }
    }
}

/// Why a feature has no copy, as a note and an answer say it.
fn copy_words(why: CopyFailure) -> String {
    Startup::new(Stage::Copy, Why::Copy(why)).words("")
}

fn copy_refused(message: String) -> EngineError {
    EngineError::Refused(Refusal::with_status("copy-failed", message, 409))
}
