//! A feature's copy as `cf feature open` and the chief's `--lead` need it: whether the project
//! can have one at all, said before anything is written, and the copy made at the opening, or
//! before a handed feature's brief is given.

use std::path::Path;

use cf_base::refusal::Refusal;
use cf_ledger::{
    ChangeBasis, FeatureChange, MessageView, NewFeature, ParticipantView, ProjectView, TaskView,
};

use super::make::Making;
use super::{copies_folder, project_folder, CopyFailure, Failed, Unready};
use crate::dispatcher::Dispatcher;
use crate::git::Git;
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
        // Everything that can be known is asked before anything is made or written.
        self.seams
            .ledger
            .borrow()
            .check_new_feature(project.id, &feature)?;
        if feature.no_copy_because.is_none() {
            if let Err(failed) = self.can_begin_a_copy(&project).await {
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

    /// What git counts of feature `project`'s task `number` as its result says it: the files
    /// and lines to its branch's head; none where it has no copy or git cannot say.
    pub async fn feature_change(
        &self,
        project: i64,
        number: i64,
    ) -> Result<Option<FeatureChange>, EngineError> {
        let project = self.known_project(project)?;
        let basis = self
            .seams
            .ledger
            .borrow()
            .feature_change_basis(project.id, number)?;
        let Some(basis) = basis else {
            return Ok(None);
        };
        let main = project_folder(&project);
        let git = Git::new(&*self.seams.copies);
        match count(git, &main, &basis).await {
            Ok(change) => Ok(Some(change)),
            Err(crate::git::Failed(said)) => {
                self.seams
                    .log
                    .warn(&format!("T-{number}'s change could not be counted: {said}"));
                Ok(None)
            }
        }
    }

    /// Refuses the launch of a window for task `number` that is under a feature whose copy is
    /// not made.
    pub(crate) fn require_its_feature_made(
        &self,
        project: i64,
        number: i64,
    ) -> Result<(), Unready> {
        if self
            .seams
            .ledger
            .borrow()
            .under_an_unmade_feature(project, number)?
        {
            return Err(Failed::new(
                CopyFailure::SourceNotMade,
                format!("T-{number}'s feature has no copy made"),
            )
            .into());
        }
        Ok(())
    }

    /// Refuses a window whose copy `copy` is, or starts from, a feature's copy that is not
    /// made.
    pub(crate) fn require_features_made(&self, copy: i64) -> Result<(), Unready> {
        if self.seams.ledger.borrow().awaits_a_features_making(copy)? {
            return Err(Failed::new(
                CopyFailure::SourceNotMade,
                format!("copy {copy} needs a feature's copy that is not made"),
            )
            .into());
        }
        Ok(())
    }

    /// Whether a feature's copy of `project` can be begun: its branch is not barred by a
    /// branch `cf`, nothing but a folder stands where the project's copies go, and the
    /// copies are kept outside the project (that folder made, and no other).
    async fn can_begin_a_copy(&self, project: &ProjectView) -> Result<(), Failed> {
        let main = project_folder(project);
        let barred = Git::new(&*self.seams.copies)
            .yes(&main, &["show-ref", "--verify", "--quiet", "refs/heads/cf"])
            .await
            .map_err(|crate::git::Failed(said)| Failed::new(CopyFailure::NoGit, said))?;
        if barred {
            return Err(Failed::new(
                CopyFailure::NotTheCopy,
                "a branch named cf stands where every copy's branch goes (cf/T-…)",
            ));
        }
        if let Some(root) = self.seams.copies.root() {
            let folder = copies_folder(&root, project);
            if folder.symlink_metadata().is_ok() && !folder.is_dir() {
                return Err(Failed::new(
                    CopyFailure::NotTheCopy,
                    format!("{} is no folder", folder.display()),
                ));
            }
        }
        self.copies_folder_made(project).await.map(drop)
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
            // Made: its owner is told where its folder is now.
            self.note_the_branch(message.id).await?;
            return Ok(true);
        }
        if let Err(why) = self.ready_feature_copy(&project, number).await? {
            self.seams.ledger.borrow_mut().give_up_task_for_cause(
                project.id,
                number,
                &copy_words(why),
                "",
            )?;
        }
        self.changed();
        self.note_the_branch(message.id).await?;
        // The making waited, and a failed one gave the task up: the brief may be gone.
        let now = self.seams.ledger.borrow().message(message.id)?;
        Ok(now.is_some_and(|message| message.state == "queued"))
    }

    /// Reads which branch the folder of the feature's copy message `message` goes into is
    /// on, and writes it for the message's words; nothing for any other message, or where
    /// git cannot say.
    pub(crate) async fn note_the_branch(&self, message: i64) -> Result<(), EngineError> {
        let folder = self.seams.ledger.borrow().feature_folder_of(message)?;
        let Some((folder, _)) = folder else {
            return Ok(());
        };
        let said = Git::new(&*self.seams.copies)
            .ask(Path::new(&folder), &["symbolic-ref", "--quiet", "HEAD"])
            .await;
        let branch = match &said {
            Ok(said) if said.code == 0 => {
                let reference = said.out.trim();
                Some(
                    reference
                        .strip_prefix("refs/heads/")
                        .unwrap_or(reference)
                        .to_owned(),
                )
            }
            // 1: a detached HEAD.
            Ok(said) if said.code == 1 => None,
            _ => {
                self.seams
                    .log
                    .warn(&format!("the branch of {folder} could not be read"));
                return Ok(());
            }
        };
        self.seams
            .ledger
            .borrow_mut()
            .note_branch(message, branch.as_deref())?;
        Ok(())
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

/// The files and lines of `basis`'s branch since what it left the target by (`git diff
/// <target>...<head>`): the target is what the project's branch was before the feature first
/// landed, where it has landed, else the branch the project's folder has checked out. Where
/// that cannot be read, the commit the feature began at, said so.
async fn count(
    git: Git<'_>,
    main: &Path,
    basis: &ChangeBasis,
) -> Result<FeatureChange, crate::git::Failed> {
    let head = commit(git, main, &format!("refs/heads/{}", basis.branch)).await?;
    let target = match &basis.before_first_landing {
        Some(was) => commit(git, main, was).await.map(|was| {
            (
                was,
                "what the project's branch was before the feature first landed".to_owned(),
            )
        }),
        // The full ref: a short name of a branch that a tag shares is no branch's name.
        None => match git.read(main, &["symbolic-ref", "--quiet", "HEAD"]).await {
            Ok(reference) => {
                let name = reference
                    .strip_prefix("refs/heads/")
                    .unwrap_or(&reference)
                    .to_owned();
                commit(git, main, &reference)
                    .await
                    .map(|commit| (commit, name))
            }
            Err(failed) => Err(failed),
        },
    };
    if let Ok((target, against)) = target {
        // No history in common (a branch of its own root) is a target that cannot be read.
        if let Ok((files, added, removed)) = numstat(git, main, &target, &head).await {
            return Ok(FeatureChange {
                files,
                added,
                removed,
                against,
            });
        }
    }
    let (files, added, removed) = numstat(git, main, &basis.base, &head).await?;
    Ok(FeatureChange {
        files,
        added,
        removed,
        against: "the commit the feature began at (the project's branch could not be read)"
            .to_owned(),
    })
}

/// The commit `name` names in `main`.
async fn commit(git: Git<'_>, main: &Path, name: &str) -> Result<String, crate::git::Failed> {
    let object = format!("{name}^{{commit}}");
    git.read(main, &["rev-parse", "--verify", "--quiet", &object])
        .await
}

/// The files, lines added and lines removed of `target...head`, renames found as
/// `git diff --stat` finds them (a renamed file is one file); a binary file is a file
/// with no lines.
async fn numstat(
    git: Git<'_>,
    main: &Path,
    target: &str,
    head: &str,
) -> Result<(u64, u64, u64), crate::git::Failed> {
    let range = format!("{target}...{head}");
    let said = git
        .read(main, &["diff", "--numstat", "--no-ext-diff", &range, "--"])
        .await?;
    Ok(said
        .lines()
        .fold((0, 0, 0), |(files, added, removed), line| {
            let mut fields = line.split('\t');
            let mut number = || {
                fields
                    .next()
                    .and_then(|field| field.parse().ok())
                    .unwrap_or(0)
            };
            let (more, fewer): (u64, u64) = (number(), number());
            (files + 1, added + more, removed + fewer)
        }))
}

/// Why a feature has no copy, as a note and an answer say it.
fn copy_words(why: CopyFailure) -> String {
    Startup::new(Stage::Copy, Why::Copy(why)).words("")
}

fn copy_refused(message: String) -> EngineError {
    EngineError::Refused(Refusal::with_status("copy-failed", message, 409))
}
