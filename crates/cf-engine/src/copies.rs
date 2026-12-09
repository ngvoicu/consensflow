//! A window's folder: the project's, or the copy its session works in (leads step 17: D1a's
//! C05 for the leads' features, a feature's copy and a task's under a feature). A copy is a git
//! worktree outside the project, made when its first window opens ([`make`]), with what a fresh
//! checkout lacks carried in ([`carry`]). The ledger says which window works where; nothing here
//! runs git for a session that has no copy, which opens in the project's folder as before.

mod accept;
mod build;
mod carry;
mod changes;
mod feature;
mod kept;
mod land;
mod make;
mod paths;
mod reflog;
mod remove;

pub use land::LandAnswer;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use cf_ledger::{ParticipantView, ProjectView};
use cf_proto::seat::Seat;
use futures_util::lock::Mutex;
use sha2::{Digest, Sha256};

use crate::dispatcher::Dispatcher;
use crate::seams::EngineError;

/// Why a copy could not be had, as a note may say it: a closed list, none of it words of git's
/// or of a hook's (D1a decision 15).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CopyFailure {
    /// Nothing names a home to keep copies in.
    NoHome,
    /// No git to run, or one that did not answer.
    NoGit,
    /// A git older than 2.38.
    OldGit,
    /// The project's folder is no repository's root, or the repository is bare.
    NotARepository,
    LinkedWorktree,
    Submodule,
    NoCommit,
    Sparse,
    Submodules,
    /// The copy it starts from has no branch to start from.
    SourceNotMade,
    /// What it starts from is not in the repository.
    NoStart,
    /// The folder or the branch holds something else than the copy.
    NotTheCopy,
    /// Git did not make the worktree.
    GitRefused,
    /// What a checkout lacks could not be carried in.
    Carry,
    /// The branch it starts from is gone.
    BranchGone,
    /// Its folder is a worktree whose checkout never finished.
    HalfMade,
    /// A file in it may be half of one carried before.
    HalfCarried,
    /// Copies would be kept inside the project's own folder.
    InsideProject,
    /// A need's work is not in what the window would start from.
    NeedNotInBase {
        task: i64,
        need: i64,
    },
    /// Whether it is could not be told.
    NeedUnread {
        task: i64,
        need: i64,
    },
}

impl CopyFailure {
    /// The words of why, as they stand after a stage.
    pub(crate) fn words(self) -> String {
        let why = match self {
            CopyFailure::NoHome => "ConsensFlow has no home folder to keep copies in",
            CopyFailure::NoGit => "git could not be run",
            CopyFailure::OldGit => "the git here is older than 2.38",
            CopyFailure::NotARepository => "the project's folder is no git repository's root",
            CopyFailure::LinkedWorktree => "the project's folder is a linked worktree",
            CopyFailure::Submodule => "the project's folder is a submodule of another repository",
            CopyFailure::NoCommit => "the repository has no commit yet",
            CopyFailure::Sparse => "the repository has a sparse checkout",
            CopyFailure::Submodules => "the repository has submodules",
            CopyFailure::SourceNotMade => "the copy it starts from is not made",
            CopyFailure::NoStart => "what it starts from is not in the repository",
            CopyFailure::NotTheCopy => "its folder or its branch holds something else",
            CopyFailure::GitRefused => "git did not make it",
            CopyFailure::Carry => "the project's files could not be copied into it",
            CopyFailure::BranchGone => "the branch it starts from is gone",
            CopyFailure::HalfMade => "its folder holds a checkout that did not finish",
            CopyFailure::HalfCarried => {
                "a file in its folder differs from the project's and may be half copied"
            }
            CopyFailure::InsideProject => {
                "ConsensFlow's copies would be inside the project's folder; set CONSENSFLOW_HOME to a folder outside it"
            }
            CopyFailure::NeedNotInBase { task, need } => {
                return format!(
                    "T-{task} could not start: the work of T-{need} is not in what its window would start from. Where T-{need} is under another feature, that feature lands first and T-{task}'s merges the project's branch; then give T-{task} again."
                );
            }
            CopyFailure::NeedUnread { task, need } => {
                return format!(
                    "T-{task} could not start: whether the work of T-{need} is in what its window would start from could not be read."
                );
            }
        };
        why.to_owned()
    }
}

/// A copy that could not be had: why, and what was said of it, for the log alone.
#[derive(Debug)]
pub(crate) struct Failed {
    pub(crate) why: CopyFailure,
    pub(crate) said: String,
}

impl Failed {
    pub(crate) fn new(why: CopyFailure, said: impl Into<String>) -> Self {
        Self {
            why,
            said: said.into(),
        }
    }
}

/// Why a window's folder could not be had.
pub(crate) enum Unready {
    Copy(Failed),
    Engine(EngineError),
}

impl From<Failed> for Unready {
    fn from(failed: Failed) -> Self {
        Unready::Copy(failed)
    }
}

impl From<EngineError> for Unready {
    fn from(cause: EngineError) -> Self {
        Unready::Engine(cause)
    }
}

impl From<cf_ledger::LedgerError> for Unready {
    fn from(cause: cf_ledger::LedgerError) -> Self {
        Unready::Engine(cause.into())
    }
}

/// The turns the makings of one project take (D1a decision 34), and the copies whose build
/// folders are being freed.
#[derive(Default)]
pub(crate) struct CopiesState {
    turns: RefCell<HashMap<i64, Rc<Mutex<()>>>>,
    freeing: RefCell<std::collections::HashSet<i64>>,
}

impl CopiesState {
    fn turn(&self, project: i64) -> Rc<Mutex<()>> {
        Rc::clone(self.turns.borrow_mut().entry(project).or_default())
    }
}

/// The folder a window of `project` works in where it has no copy: the project's, as the
/// system names it, its links resolved (a Mac's `/var/folders/…` is `/private/var/folders/…`,
/// and `/tmp` is `/private/tmp`). ConsensFlow's folder for a window is so the folder its harness
/// has: a window's program is given its folder only as its working folder, which the system
/// resolves (no `PWD` reaches it), so every harness already saw, and wrote in its records, the
/// real path (T-783, T-1036). The launch is prepared for that folder too. It changes nothing a
/// harness sees, and fixes no screen of Devin's (T-724's finding 1, T-1038). On Windows a folder
/// is as the project names it, its real path being a verbatim one programs do not take
/// (`cf_base::file::real_path`).
pub(crate) fn project_folder(project: &ProjectView) -> PathBuf {
    cf_base::file::real_path(std::path::Path::new(&project.directory))
}

/// The folder of `project`'s copies under `root`: its id and six hex of its folder and when it
/// was made, so that no other project's or another ledger's copies go into it.
pub(crate) fn copies_folder(root: &std::path::Path, project: &ProjectView) -> PathBuf {
    let digest = Sha256::digest(format!("{}\n{}", project.directory, project.created_at));
    let hex: String = digest
        .iter()
        .take(3)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    root.join(format!("{}-{hex}", project.id))
}

/// A window's copy, as the trust its harness asks of reads it (D1a decision 21).
pub(crate) struct InCopy {
    /// The copy's folder, where the window works.
    pub(crate) folder: String,
    /// Whether a yes to its harness's question there trusts no more than the project's folder.
    pub(crate) as_project: bool,
}

impl Dispatcher {
    /// The folder a window of `participant` works in, resolved once, before its first use: its
    /// session's copy, made ready, or the project's folder (D1a decision 20). `task` is the one
    /// whose work the window holds, whose needs the copy must hold.
    pub(crate) async fn window_folder(
        &self,
        project: &ProjectView,
        participant: &ParticipantView,
        task: Option<i64>,
    ) -> Result<PathBuf, Unready> {
        // A feature's copy is made by its own making alone: a task under one whose copy is
        // not made fails its launch, wherever it is placed (`--of` another copy included).
        if let Some(number) = task {
            self.require_its_feature_made(project.id, number)?;
        }
        if participant.copy.is_none() {
            return Ok(project_folder(project));
        }
        let Some(copy) = self
            .seams
            .ledger
            .borrow()
            .participant_copy(participant.id)?
        else {
            return Ok(project_folder(project));
        };
        let turn = self.copies.turn(project.id);
        let _taken = turn.lock().await;
        // A feature's copy is made by its own making alone (`feature`): a task's window
        // neither makes it nor starts from it before that.
        self.require_features_made(copy)?;
        make::Making::new(self, project).ready(copy, task).await
    }

    /// The copy `participant`'s window works in, where its session has one this ledger made of
    /// `project`'s repository, and whether a yes that trusts `root` there trusts no more than the
    /// project's folder: `root` is the project's folder, or exactly the copy this ledger made for
    /// the window, each as the system names them (D1a decision 21; copy-per-task's question 5,
    /// the owner's: a copy is trusted as its project is).
    /// Any other root is not, whatever the harness's adapter said of it: another repository's,
    /// or a folder above the project's. None where the window works in the project's folder,
    /// whose questions are answered as they always were.
    pub(crate) async fn in_copy(
        &self,
        project: &ProjectView,
        participant: &ParticipantView,
        root: &str,
    ) -> Result<Option<InCopy>, EngineError> {
        if participant.copy.is_none() {
            return Ok(None);
        }
        let row = {
            let ledger = self.seams.ledger.borrow();
            match ledger.participant_copy(participant.id)? {
                Some(copy) => ledger.copy(copy)?,
                None => return Ok(None),
            }
        };
        let folder = match (row.folder, row.made_at) {
            (Some(folder), Some(_)) if row.project_id == project.id => folder,
            _ => return Ok(None),
        };
        // Read off the engine's thread: a folder that stops answering holds no other window
        // (T-2232). One that cannot be named trusts nothing.
        let (root, chosen, own) = (
            PathBuf::from(root),
            PathBuf::from(&project.directory),
            PathBuf::from(&folder),
        );
        let as_project = carry::apart(&*self.seams.copies, move || {
            let Ok(root) = std::fs::canonicalize(root) else {
                return Ok(false);
            };
            // The project's folder, or exactly this window's own copy (a harness whose yes
            // trusts the folder it was started in, as agy's does): neither is wider than the
            // project. A folder above, beside or inside the copy, or another copy, is not.
            Ok([chosen, own]
                .into_iter()
                .any(|folder| std::fs::canonicalize(folder).is_ok_and(|folder| folder == root)))
        })
        .await
        .unwrap_or(false);
        Ok(Some(InCopy { folder, as_project }))
    }

    /// The refusal of a path inside the project, where a copy or its folder would go.
    pub(crate) fn inside_the_project(&self, path: &Path) -> Failed {
        Failed::new(
            CopyFailure::InsideProject,
            format!("{} is inside the project's folder", path.display()),
        )
    }

    /// The folder `project`'s copies are kept in, made and as the system names it: refused,
    /// with nothing made, where it would lie in the project's folder (a home inside it).
    pub(crate) async fn copies_folder_made(
        &self,
        project: &ProjectView,
    ) -> Result<PathBuf, Failed> {
        let root = self
            .seams
            .copies
            .root()
            .ok_or_else(|| Failed::new(CopyFailure::NoHome, "no ConsensFlow home"))?;
        let folder = copies_folder(&root, project);
        if paths::would_go_into(&folder, &project_folder(project)) {
            return Err(self.inside_the_project(&folder));
        }
        let made = root.clone();
        let real = carry::apart(&*self.seams.copies, move || {
            std::fs::create_dir_all(&made).map(|()| cf_base::file::real_path(&made))
        })
        .await
        .map_err(|cause| {
            Failed::new(CopyFailure::NoHome, format!("{}: {cause}", root.display()))
        })?;
        Ok(copies_folder(&real, project))
    }

    /// The further folder a window is given (`Launch::also`): the project's copies folder for
    /// a coordinator of a project that has a lead or a feature, made if it was not, so that its
    /// harness finds it there; none otherwise. A folder that cannot be made is logged, and the
    /// window opens as it would.
    pub(crate) async fn also_for(
        &self,
        project: &ProjectView,
        participant: &ParticipantView,
    ) -> Result<Vec<String>, EngineError> {
        if !participant.seat().coordinates() {
            return Ok(Vec::new());
        }
        let has_lead = project
            .participants
            .iter()
            .any(|held| held.seat() == Seat::Lead);
        if !has_lead && !self.seams.ledger.borrow().has_feature(project.id)? {
            return Ok(Vec::new());
        }
        let folder = match self.copies_folder_made(project).await {
            Ok(folder) => folder,
            Err(failed) => {
                self.seams
                    .log
                    .warn(&format!("no copies folder: {}", failed.said));
                return Ok(Vec::new());
            }
        };
        let made = folder.clone();
        if let Err(cause) =
            carry::apart(&*self.seams.copies, move || std::fs::create_dir_all(made)).await
        {
            self.seams.log.warn(&format!(
                "the copies folder {} could not be made: {cause}",
                folder.display()
            ));
            return Ok(Vec::new());
        }
        Ok(vec![folder.to_string_lossy().into_owned()])
    }
}
