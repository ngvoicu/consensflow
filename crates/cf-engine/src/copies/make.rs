//! Making a copy (D1a decisions 11 to 17): `git worktree add` from the commit the project has
//! checked out, or from the copy's start, under the first free folder and branch, which are
//! written to the row before git is asked. A making that stopped is taken up under the same
//! names, a folder that is gone is made again at its path from its branch, and nothing is
//! touched that is not the copy's. What the folder is decides, not git's exit code: a project's
//! own checkout hook can fail after the copy is whole.
//!
//! A folder is taken for the copy only where git, asked in it, says it is a worktree of this
//! repository (a registration alone outlives its folder); and one not made yet, or whose carry
//! did not finish, only with its checkout whole. A mark beside the folder stands from before a
//! worktree is added until what it lacks is carried and written to the row.

use std::path::{Path, PathBuf};

use cf_ledger::{CopyRow, Named, ProjectView};

use super::paths::{identical, would_go_into};
use super::{carry, project_folder, CopyFailure, Failed, Unready};
use crate::dispatcher::Dispatcher;
use crate::git::{self, Git};

/// The oldest git a copy is made with (D1a decision 45).
const OLDEST: (u32, u32) = (2, 38);

/// The most folders and branches a copy's names are looked for in.
const MOST_TAKEN: u32 = 100;

/// A worktree of the repository, as `git worktree list` says it.
struct Worktree {
    path: PathBuf,
    head: String,
    branch: Option<String>,
    /// Git says its registration has nothing behind it.
    prunable: bool,
}

fn refused(why: CopyFailure) -> impl Fn(git::Failed) -> Failed {
    move |git::Failed(said)| Failed::new(why, said)
}

fn no_git(failed: git::Failed) -> Failed {
    refused(CopyFailure::NoGit)(failed)
}

/// Whether two paths are one folder: as the system names them where both are there, as
/// written where one is not.
fn same_folder(one: &Path, other: &Path) -> bool {
    match (std::fs::canonicalize(one), std::fs::canonicalize(other)) {
        (Ok(one), Ok(other)) => one == other,
        _ => {
            let written = |path: &Path| {
                let path = path.to_string_lossy().replace('\\', "/");
                if cfg!(windows) {
                    path.to_lowercase()
                } else {
                    path
                }
            };
            written(one) == written(other)
        }
    }
}

/// The mark that stands beside a copy's folder while what it lacks is not carried in.
fn carrying_mark(folder: &Path) -> PathBuf {
    let mut name = folder.file_name().unwrap_or_default().to_os_string();
    name.push(".carrying");
    folder.with_file_name(name)
}

/// One copy's making.
pub(super) struct Making<'a> {
    dispatcher: &'a Dispatcher,
    project: &'a ProjectView,
    /// The project's folder.
    main: PathBuf,
}

impl<'a> Making<'a> {
    pub(super) fn new(dispatcher: &'a Dispatcher, project: &'a ProjectView) -> Self {
        Self {
            dispatcher,
            project,
            main: project_folder(project),
        }
    }

    fn git(&self) -> Git<'a> {
        Git::new(&*self.dispatcher.seams.copies)
    }

    fn row(&self, copy: i64) -> Result<CopyRow, Unready> {
        Ok(self.dispatcher.seams.ledger.borrow().copy(copy)?)
    }

    /// The folder of copy `copy`, made where it was not or is gone, with what it must hold of
    /// `task`'s needs.
    pub(super) async fn ready(&self, copy: i64, task: Option<i64>) -> Result<PathBuf, Unready> {
        let row = self.row(copy)?;
        let folder = row.folder.as_deref().map(PathBuf::from);
        let there = folder
            .as_deref()
            .is_some_and(|folder| folder.symlink_metadata().is_ok());
        let made = row.made_at.is_some();
        // A copy made and carried is its window's to go on in, on whatever branch it is.
        if let (Some(folder), true, true) = (&folder, made, there) {
            if !carrying_mark(folder).exists() {
                self.worktree_in(folder).await?;
                self.needs_in(task, folder, "HEAD").await?;
                return Ok(folder.clone());
            }
        }
        // What the switch asked of the checkout is asked again at every making (D1a 17).
        self.can_have_copies().await?;
        let (folder, recovering) = match (row.named_at.is_some(), folder) {
            (true, Some(folder)) if there => {
                self.whole(&row, &folder).await?;
                self.needs_in(task, &folder, "HEAD").await?;
                (folder, true)
            }
            (true, Some(folder)) => {
                self.make_again(&row, &folder, task).await?;
                (folder, false)
            }
            _ => (self.make(&row, task).await?, false),
        };
        self.carry_into(row.id, &folder, recovering).await?;
        Ok(folder)
    }

    /// Carries what the checkout lacks, writes it to the row, and takes the mark away.
    async fn carry_into(&self, copy: i64, folder: &Path, recovering: bool) -> Result<(), Unready> {
        self.mark(folder).await?;
        let done = carry::carry(
            self.git(),
            &*self.dispatcher.seams.copies,
            &self.main,
            folder,
            recovering,
        )
        .await?;
        if !done.left.is_empty() {
            self.dispatcher.seams.log.warn(&format!(
                "{}: not carried, a link of the copy's being in the way: {}",
                folder.display(),
                done.left.join(", ")
            ));
        }
        self.dispatcher
            .seams
            .ledger
            .borrow_mut()
            .copy_made(copy, &done.carried)?;
        let mark = carrying_mark(folder);
        carry::apart(&*self.dispatcher.seams.copies, move || {
            std::fs::remove_file(mark)
        })
        .await
        .map_err(|cause| Failed::new(CopyFailure::Carry, cause))?;
        Ok(())
    }

    /// Writes the mark beside `folder`.
    async fn mark(&self, folder: &Path) -> Result<(), Failed> {
        let mark = carrying_mark(folder);
        carry::apart(&*self.dispatcher.seams.copies, move || {
            std::fs::write(mark, "")
        })
        .await
        .map_err(|cause| Failed::new(CopyFailure::Carry, cause))
    }

    /// The worktree of this repository that `folder` is, as git says it when asked there: its
    /// registration alone says nothing of what stands at the path now.
    async fn worktree_in(&self, folder: &Path) -> Result<Worktree, Failed> {
        let not_it = |said: String| {
            Failed::new(
                CopyFailure::NotTheCopy,
                format!("{} is no worktree of the project: {said}", folder.display()),
            )
        };
        let listed = self
            .worktree_at(folder)
            .await?
            .filter(|worktree| !worktree.prunable)
            .ok_or_else(|| not_it("not registered there".to_owned()))?;
        let asked = [
            "rev-parse",
            "--path-format=absolute",
            "--show-toplevel",
            "--git-common-dir",
        ];
        let there = self
            .git()
            .read(folder, &asked)
            .await
            .map_err(|git::Failed(said)| not_it(said))?;
        let ours = self
            .git()
            .read(
                &self.main,
                &["rev-parse", "--path-format=absolute", "--git-common-dir"],
            )
            .await
            .map_err(no_git)?;
        let mut there = there.lines();
        let (top, common) = (there.next(), there.next());
        if !top.is_some_and(|top| identical(Path::new(top), folder))
            || !common.is_some_and(|common| identical(Path::new(common), Path::new(&ours)))
        {
            return Err(not_it("another repository or folder".to_owned()));
        }
        self.git()
            .read(
                folder,
                &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"],
            )
            .await
            .map_err(|git::Failed(said)| not_it(said))?;
        Ok(listed)
    }

    /// Refuses a folder a window cannot be given as the copy that was being made: it is the
    /// copy's worktree, on its branch (and at its base, where it was never made), with its
    /// checkout whole.
    async fn whole(&self, row: &CopyRow, folder: &Path) -> Result<(), Unready> {
        let worktree = self.worktree_in(folder).await?;
        let moved = row.made_at.is_none() && Some(&worktree.head) != row.base.as_ref();
        if worktree.branch.as_deref() != row.branch.as_deref() || moved {
            return Err(Failed::new(
                CopyFailure::NotTheCopy,
                format!("{} is not the copy", folder.display()),
            )
            .into());
        }
        self.nothing_missing(folder).await?;
        self.no_submodules_in(&worktree.head).await?;
        Ok(())
    }

    /// Refuses a checkout with a file of its commit missing: a worktree added and never filled.
    async fn nothing_missing(&self, folder: &Path) -> Result<(), Failed> {
        let status = [
            "status",
            "--porcelain",
            "-z",
            "--untracked-files=no",
            "--no-renames",
        ];
        let entries = self
            .git()
            .names(folder, &status)
            .await
            .map_err(refused(CopyFailure::HalfMade))?;
        if entries
            .iter()
            .any(|entry| entry.chars().take(2).any(|state| state == 'D'))
        {
            return Err(Failed::new(
                CopyFailure::HalfMade,
                format!("{} lacks files of its commit", folder.display()),
            ));
        }
        Ok(())
    }

    /// A copy's first making: from its start, under the first free names, written first.
    async fn make(&self, row: &CopyRow, task: Option<i64>) -> Result<PathBuf, Unready> {
        let start = self.start_of(row).await?;
        self.no_submodules_in(&start).await?;
        self.needs_in(task, &self.main, &start).await?;
        let copies = self.dispatcher.copies_folder_made(self.project).await?;
        let (folder, branch) = self.free_names(row, &copies).await?;
        self.dispatcher.seams.ledger.borrow_mut().copy_named(
            row.id,
            &Named {
                folder: folder.to_string_lossy().into_owned(),
                branch: branch.clone(),
                base: start.clone(),
            },
        )?;
        self.add(&folder, &branch, Some(&start), &start).await?;
        Ok(folder)
    }

    /// A copy whose names are written and whose folder is gone: made again at its path from
    /// its branch (D1a decision 14), or, where the making stopped before the branch was made,
    /// under the same names from its base.
    async fn make_again(
        &self,
        row: &CopyRow,
        folder: &Path,
        task: Option<i64>,
    ) -> Result<(), Unready> {
        let (Some(branch), Some(base)) = (row.branch.as_deref(), row.base.as_deref()) else {
            return Err(Failed::new(CopyFailure::NotTheCopy, "a copy with no names").into());
        };
        let at = self.commit_of(&format!("refs/heads/{branch}")).await?;
        let made = row.made_at.is_some();
        match at {
            Some(head) => {
                if !made && head != base {
                    return Err(Failed::new(
                        CopyFailure::NotTheCopy,
                        format!("{branch} is elsewhere than the copy's base"),
                    )
                    .into());
                }
                self.no_submodules_in(&head).await?;
                self.needs_in(task, &self.main, &head).await?;
                self.add(folder, branch, None, &head).await
            }
            None if !made => {
                self.no_submodules_in(base).await?;
                self.needs_in(task, &self.main, base).await?;
                self.add(folder, branch, Some(base), base).await
            }
            None => Err(Failed::new(CopyFailure::NotTheCopy, format!("{branch} is gone")).into()),
        }
    }

    /// `git worktree add`, new branch and all from `from` where one is given, and then whether
    /// it made the folder on its branch at `at`.
    async fn add(
        &self,
        folder: &Path,
        branch: &str,
        from: Option<&str>,
        at: &str,
    ) -> Result<(), Unready> {
        // Asked of every path anything is made at: a row's folder was named by another start,
        // under a home that may lie elsewhere now.
        if would_go_into(folder, &self.main) {
            return Err(self.dispatcher.inside_the_project(folder).into());
        }
        if let Some(above) = folder.parent() {
            let above = above.to_path_buf();
            carry::apart(&*self.dispatcher.seams.copies, move || {
                std::fs::create_dir_all(above)
            })
            .await
            .map_err(|cause| Failed::new(CopyFailure::GitRefused, cause))?;
        }
        self.mark(folder).await?;
        let folder_words = folder.to_string_lossy().into_owned();
        let args: Vec<&str> = match from {
            Some(from) => vec!["worktree", "add", "-b", branch, &folder_words, from],
            None => vec!["worktree", "add", &folder_words, branch],
        };
        let said = self
            .git()
            .change(&self.main, &args)
            .await
            .map_err(refused(CopyFailure::GitRefused))?;
        let made = self.worktree_in(folder).await.is_ok_and(|worktree| {
            worktree.branch.as_deref() == Some(branch) && worktree.head == at
        });
        if made {
            self.nothing_missing(folder).await?;
            if said.code != 0 {
                self.dispatcher.seams.log.warn(&format!(
                    "{} was made, and git ended with {}: {}",
                    folder.display(),
                    said.code,
                    said.err.trim_end()
                ));
            }
            Ok(())
        } else {
            Err(Failed::new(CopyFailure::GitRefused, said.err.trim_end()).into())
        }
    }

    /// The commit a new copy starts from: the commit its row names, else the branch it names
    /// or that of the copy it starts from, else what the project has checked out. A branch is
    /// read as a branch alone: one that is gone is never a tag of its name.
    async fn start_of(&self, row: &CopyRow) -> Result<String, Unready> {
        let from = match row.from_copy_id {
            Some(from) => Some(self.row(from)?),
            None => None,
        };
        let (name, reference) = match (&row.start_from, &from) {
            (Some(commit), _) if is_commit(commit) => (commit.clone(), commit.clone()),
            (Some(branch), _) => (branch.clone(), format!("refs/heads/{branch}")),
            // Never the project's checked-out commit in place of a copy's branch.
            (None, Some(from)) => {
                let branch = from.branch.clone().ok_or_else(|| {
                    Failed::new(
                        CopyFailure::SourceNotMade,
                        "the copy it starts from has no branch",
                    )
                })?;
                let reference = format!("refs/heads/{branch}");
                (branch, reference)
            }
            (None, None) => ("HEAD".to_owned(), "HEAD".to_owned()),
        };
        self.commit_of(&reference).await?.ok_or_else(|| {
            let why = if from.is_some() {
                CopyFailure::BranchGone
            } else {
                CopyFailure::NoStart
            };
            Failed::new(why, format!("{name} is not there")).into()
        })
    }

    /// The commit `name` names, where it names one.
    async fn commit_of(&self, name: &str) -> Result<Option<String>, Unready> {
        let object = format!("{name}^{{commit}}");
        let said = self
            .git()
            .ask(&self.main, &["rev-parse", "--verify", "--quiet", &object])
            .await
            .map_err(no_git)?;
        Ok((said.code == 0).then(|| said.out.trim().to_owned()))
    }

    /// The first folder and branch of `row`'s task nobody has: `T-<n>` and `cf/T-<n>`, then
    /// with `-2`, `-3` (D1a decision 6: no branch is ever deleted).
    async fn free_names(&self, row: &CopyRow, copies: &Path) -> Result<(PathBuf, String), Unready> {
        let named = self
            .dispatcher
            .seams
            .ledger
            .borrow()
            .copies(self.project.id)?;
        let worktrees = self.worktrees().await?;
        for taken in 1..=MOST_TAKEN {
            let suffix = if taken == 1 {
                String::new()
            } else {
                format!("-{taken}")
            };
            let folder = copies.join(format!("T-{}{suffix}", row.task_number));
            let branch = format!("cf/T-{}{suffix}", row.task_number);
            let written = folder.to_string_lossy();
            if folder.symlink_metadata().is_ok()
                || named.iter().any(|other| {
                    other.folder.as_deref() == Some(&*written)
                        || other.branch.as_deref() == Some(&*branch)
                })
                || worktrees
                    .iter()
                    .any(|held| same_folder(&held.path, &folder))
            {
                continue;
            }
            let reference = format!("refs/heads/{branch}");
            if self
                .git()
                .yes(&self.main, &["show-ref", "--verify", "--quiet", &reference])
                .await
                .map_err(no_git)?
            {
                continue;
            }
            // A name with refs below it is taken too: git can't make the ref a folder of
            // refs already stands where.
            let below = format!("refs/heads/{branch}/");
            let held = self
                .git()
                .read(
                    &self.main,
                    &["for-each-ref", "--count=1", "--format=%(refname)", &below],
                )
                .await
                .map_err(no_git)?;
            if !held.is_empty() {
                continue;
            }
            return Ok((folder, branch));
        }
        Err(Failed::new(CopyFailure::NotTheCopy, "no free name for it").into())
    }

    async fn worktrees(&self) -> Result<Vec<Worktree>, Failed> {
        let said = self
            .git()
            .names(&self.main, &["worktree", "list", "--porcelain", "-z"])
            .await
            .map_err(no_git)?;
        let mut worktrees: Vec<Worktree> = Vec::new();
        for field in said {
            if let Some(path) = field.strip_prefix("worktree ") {
                worktrees.push(Worktree {
                    path: PathBuf::from(path),
                    head: String::new(),
                    branch: None,
                    prunable: false,
                });
            } else if let Some(last) = worktrees.last_mut() {
                if let Some(head) = field.strip_prefix("HEAD ") {
                    head.clone_into(&mut last.head);
                } else if let Some(branch) = field.strip_prefix("branch refs/heads/") {
                    last.branch = Some(branch.to_owned());
                } else if field.split(' ').next() == Some("prunable") {
                    last.prunable = true;
                }
            }
        }
        Ok(worktrees)
    }

    /// The worktree of the project's repository at `folder`.
    async fn worktree_at(&self, folder: &Path) -> Result<Option<Worktree>, Failed> {
        Ok(self
            .worktrees()
            .await?
            .into_iter()
            .find(|worktree| same_folder(&worktree.path, folder)))
    }

    /// Refuses where a need of `task` brought work that `start`, read in `folder`, does not
    /// hold, or where that cannot be told (D1a decision 16).
    async fn needs_in(&self, task: Option<i64>, folder: &Path, start: &str) -> Result<(), Unready> {
        let Some(task) = task else {
            return Ok(());
        };
        let needs = self
            .dispatcher
            .seams
            .ledger
            .borrow()
            .need_heads(self.project.id, task)?;
        for (need, head) in needs {
            match self
                .git()
                .yes(folder, &["merge-base", "--is-ancestor", &head, start])
                .await
            {
                Ok(true) => {}
                Ok(false) => {
                    return Err(Failed::new(
                        CopyFailure::NeedNotInBase { task, need },
                        format!("{head} is not in {start}"),
                    )
                    .into())
                }
                Err(git::Failed(said)) => {
                    return Err(Failed::new(CopyFailure::NeedUnread { task, need }, said).into())
                }
            }
        }
        Ok(())
    }

    /// What every making asks of the project's folder (D1a decision 45).
    pub(super) async fn can_have_copies(&self) -> Result<(), Failed> {
        let git = self.git();
        let version = git.read(&self.main, &["--version"]).await.map_err(no_git)?;
        if version_of(&version).is_none_or(|version| version < OLDEST) {
            return Err(Failed::new(CopyFailure::OldGit, version));
        }
        let bare = git
            .ask(&self.main, &["rev-parse", "--is-bare-repository"])
            .await
            .map_err(no_git)?;
        if bare.code != 0 || bare.out.trim() != "false" {
            return Err(Failed::new(CopyFailure::NotARepository, bare.err));
        }
        let not_a_repository = refused(CopyFailure::NotARepository);
        let top = git
            .read(&self.main, &["rev-parse", "--show-toplevel"])
            .await
            .map_err(&not_a_repository)?;
        if !same_folder(Path::new(&top), &self.main) {
            return Err(Failed::new(
                CopyFailure::NotARepository,
                format!("the repository's root is {top}"),
            ));
        }
        let own = git
            .read(&self.main, &["rev-parse", "--git-dir"])
            .await
            .map_err(&not_a_repository)?;
        let common = git
            .read(&self.main, &["rev-parse", "--git-common-dir"])
            .await
            .map_err(&not_a_repository)?;
        if !same_folder(&self.main.join(own), &self.main.join(common)) {
            return Err(Failed::new(
                CopyFailure::LinkedWorktree,
                "a linked worktree",
            ));
        }
        let above = git
            .read(
                &self.main,
                &["rev-parse", "--show-superproject-working-tree"],
            )
            .await
            .map_err(&not_a_repository)?;
        if !above.is_empty() {
            return Err(Failed::new(CopyFailure::Submodule, above));
        }
        if self.head_missing().await? {
            return Err(Failed::new(CopyFailure::NoCommit, "no commit"));
        }
        let sparse = git
            .ask(&self.main, &["config", "--bool", "core.sparseCheckout"])
            .await
            .map_err(no_git)?;
        if sparse.out.trim() == "true" {
            return Err(Failed::new(CopyFailure::Sparse, "sparse checkout is on"));
        }
        let listed = git
            .names(&self.main, &["ls-files", "-z", "--", ".gitmodules"])
            .await
            .map_err(no_git)?;
        if !listed.is_empty() {
            return Err(Failed::new(
                CopyFailure::Submodules,
                ".gitmodules is tracked",
            ));
        }
        self.no_submodules_in("HEAD").await
    }

    async fn head_missing(&self) -> Result<bool, Failed> {
        let said = self
            .git()
            .ask(
                &self.main,
                &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"],
            )
            .await
            .map_err(no_git)?;
        Ok(said.code != 0)
    }

    async fn no_submodules_in(&self, commit: &str) -> Result<(), Failed> {
        let modules = format!("{commit}:.gitmodules");
        let said = self
            .git()
            .ask(&self.main, &["cat-file", "-e", &modules])
            .await
            .map_err(no_git)?;
        if said.code == 0 {
            return Err(Failed::new(CopyFailure::Submodules, modules));
        }
        Ok(())
    }
}

/// Whether `text` is a whole commit's hash.
fn is_commit(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// `git version 2.55.0` (and what a build adds after), as its first two numbers.
fn version_of(said: &str) -> Option<(u32, u32)> {
    let mut numbers = said
        .strip_prefix("git version ")?
        .split('.')
        .map(|part| part.trim().parse::<u32>().ok());
    Some((numbers.next()??, numbers.next()??))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_git_version_is_its_first_two_numbers() {
        assert_eq!(version_of("git version 2.38.0"), Some((2, 38)));
        assert_eq!(version_of("git version 2.52.0.windows.1"), Some((2, 52)));
        assert_eq!(
            version_of("git version 2.54.0 (Apple Git-156)"),
            Some((2, 54))
        );
        assert_eq!(version_of("hg 6.0"), None);
        assert!((2, 37) < OLDEST && (3, 0) > OLDEST);
    }
}
