//! A task's and a feature's Changes (leads step 24b; D1a's C10; the step's contract, section
//! 4): the files its copy changed against what it is compared with, a page at a time, and one
//! file's diff, a part at a time. They take no turn, write nothing and run git with optional
//! locks and the file monitor off. Every read is bounded below git's 64 MiB a stream and the
//! bridge's 16 MiB a frame; what cannot be read in its time is refused whole, never answered in
//! part. A carried path is never listed or shown: what is carried is the person's local
//! settings, a token among them.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use cf_base::refusal::Refusal;
use cf_ledger::{ChangesBasis, ProjectView, HISTORY_PART};
use cf_proto::changes::{Against, ChangePart, ChangedFile, ChangesPage, Cut, TooLarge};
use sha2::{Digest, Sha256};

use super::accept::{checked_out, is_carried, is_its_worktree, path_batches, same_folder};
use super::{carry, project_folder};
use crate::dispatcher::Dispatcher;
use crate::git::{self, Git};
use crate::seams::EngineError;

/// Files a page.
pub const PAGE_FILES: usize = 500;
/// Path bytes a page; a page holds one file at least.
pub const PAGE_PATH_BYTES: usize = 256 * 1024;
/// The longest path listed, in bytes.
pub const PATH_MOST: usize = 4096;
/// The most bytes a side of a file whose diff is run may hold (2 MiB: at most 40.3 MiB of
/// diff, under git's 64 MiB a stream).
pub const FILE_MOST: u64 = 2 * 1024 * 1024;
/// Parts of one diff shown; past them the diff is cut.
pub const PARTS_MOST: usize = 32;
/// The largest new file whose lines ConsensFlow counts, and what one page counts at most.
pub const COUNT_FILE_MOST: u64 = 1024 * 1024;
pub const COUNT_PAGE_MOST: u64 = 16 * 1024 * 1024;
/// How much of a file git reads for a NUL to call it binary.
const BINARY_TEST: usize = 8000;

/// The id git gives no object.
const NO_OBJECT: &str = "0000000000000000000000000000000000000000";

/// What is compared, read anew for each call.
struct Compared {
    against: Against,
    /// The commit compared from.
    from: String,
    /// The commit compared to; none: the copy's working tree.
    to: Option<String>,
    /// Where the diff runs: the copy's folder with a working tree, the project's without.
    folder: PathBuf,
    number: i64,
    carried: Vec<String>,
}

impl Compared {
    /// `<from>`, and `<to>` where there is one.
    fn ends(&self) -> Vec<&str> {
        let mut ends = vec![self.from.as_str()];
        if let Some(to) = &self.to {
            ends.push(to.as_str());
        }
        ends
    }

    /// A read that failed: the refusal, the whole read with it (section 4.3).
    fn unread(&self) -> EngineError {
        unread(self.number, &self.from, &self.folder)
    }
}

/// One record of `git diff --raw -z`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Record {
    path: String,
    before_mode: String,
    after_mode: String,
    before_id: String,
    after_id: String,
    status: char,
}

/// One file changed, before its page is counted.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Listed {
    path: String,
    status: &'static str,
    untracked: bool,
}

/// What one page of a list holds, before git counts it.
#[derive(Debug, PartialEq, Eq)]
struct Paged {
    page: Vec<Listed>,
    next: Option<String>,
    total: u64,
    carried_hidden: u64,
    unlisted: u64,
}

/// A new file not in git, as it was opened.
enum Opened {
    /// A regular file, opened as the one its path named: its bytes up to the bound, whether it
    /// is executable, and its size.
    File {
        bytes: Vec<u8>,
        size: u64,
        executable: bool,
    },
    /// A link, as where it leads; never followed.
    Link(String),
    /// A folder or anything else: no text.
    Other,
}

impl Dispatcher {
    /// `changes.list`: the page of task `number`'s changed files after `after`; `whole`, for a
    /// feature that has landed, since before its first landing.
    pub async fn changes_list(
        &self,
        project: i64,
        number: i64,
        after: Option<String>,
        whole: bool,
    ) -> Result<ChangesPage, EngineError> {
        let project = self.known_project(project)?;
        let basis = self
            .seams
            .ledger
            .borrow()
            .changes_basis(project.id, number)?;
        let git = Git::new(&*self.seams.copies);
        let compared = self.compared(git, &project, &basis, whole).await?;
        let records = self.read(git, &compared, &[]).await?;
        let new = match compared.to {
            None => self.new_files(git, &compared, &[]).await?,
            Some(_) => Vec::new(),
        };
        let mut listed: Vec<Listed> = records
            .iter()
            .map(|record| Listed {
                path: record.path.clone(),
                status: status(record.status),
                untracked: false,
            })
            .collect();
        listed.extend(new.into_iter().map(|path| Listed {
            path,
            status: "added",
            untracked: true,
        }));
        let paged = page_of(listed, &compared.carried, after.as_deref());
        let counted = self.counted(git, &compared, &paged.page).await?;
        Ok(ChangesPage {
            against: compared.against,
            files: counted.files,
            next: paged.next,
            total: paged.total,
            carried_hidden: (paged.carried_hidden > 0).then_some(paged.carried_hidden),
            unlisted: (paged.unlisted > 0).then_some(paged.unlisted),
            counts_unread: counted.unread,
        })
    }

    /// `changes.file`: the part from character `from` of the diff of `path`, one of task
    /// `number`'s changed files.
    pub async fn changes_file(
        &self,
        project: i64,
        number: i64,
        path: &str,
        from: u64,
        whole: bool,
    ) -> Result<ChangePart, EngineError> {
        let path = valid_path(path)?;
        let project = self.known_project(project)?;
        let basis = self
            .seams
            .ledger
            .borrow()
            .changes_basis(project.id, number)?;
        let git = Git::new(&*self.seams.copies);
        let compared = self.compared(git, &project, &basis, whole).await?;
        let not_among = || {
            EngineError::Refused(Refusal::with_status(
                "unknown-change",
                format!("{path} is not among T-{number}'s changes"),
                404,
            ))
        };
        if hidden(&path, &compared.carried) {
            return Err(not_among());
        }
        let record = self
            .read(git, &compared, std::slice::from_ref(&path))
            .await?
            .into_iter()
            .find(|record| record.path == path);
        let whole_text = match record {
            Some(record) => self.tracked_diff(git, &compared, &record).await?,
            None => {
                let new = match compared.to {
                    None => {
                        self.new_files(git, &compared, std::slice::from_ref(&path))
                            .await?
                    }
                    Some(_) => Vec::new(),
                };
                if !new.contains(&path) {
                    return Err(not_among());
                }
                self.new_file_diff(&compared, &path).await?
            }
        };
        Ok(part_of(compared.against, whole_text, from))
    }

    /// What `basis` is compared with (section 4.1).
    async fn compared(
        &self,
        git: Git<'_>,
        project: &ProjectView,
        basis: &ChangesBasis,
        whole: bool,
    ) -> Result<Compared, EngineError> {
        let main = project_folder(project);
        let number = basis.number;
        let (Some(branch), Some(base), Some(folder)) = (
            basis.copy.branch.clone(),
            basis.copy.base.clone(),
            basis.copy.folder.clone(),
        ) else {
            return Err(EngineError::Refused(Refusal::with_status(
                "not-made",
                format!("T-{number}'s copy was never made: there is nothing to compare"),
                409,
            )));
        };
        let failed = |said: git::Failed| {
            self.seams
                .log
                .warn(&format!("T-{number}'s changes: {}", said.0));
            unread(number, &base, &main)
        };
        let tip = match commit(git, &main, &format!("refs/heads/{branch}"))
            .await
            .map_err(failed)?
        {
            Some(tip) => tip,
            None => {
                return Err(EngineError::Refused(Refusal::with_status(
                    "branch-gone",
                    format!("T-{number}'s branch {branch} is no longer in the repository"),
                    409,
                )))
            }
        };
        // An accepted task: what its accept brought, committed work alone.
        if let (true, Some(brought)) = (basis.accepted && !basis.feature, &basis.brought_head) {
            let range = format!("{base}..{brought}");
            let merge = git
                .read(
                    &main,
                    &[
                        "rev-list",
                        "--first-parent",
                        "--merges",
                        "--parents",
                        "-n",
                        "1",
                        &range,
                    ],
                )
                .await
                .map_err(failed)?;
            let mut from = merge
                .split_whitespace()
                .nth(2)
                .map_or(base.clone(), str::to_owned);
            // An earlier accept of the same copy brought its own work: start after it.
            for earlier in &basis.brought_before {
                if earlier != brought
                    && ancestor(git, &main, earlier, brought)
                        .await
                        .map_err(failed)?
                    && ancestor(git, &main, &from, earlier).await.map_err(failed)?
                {
                    from = earlier.clone();
                    break;
                }
            }
            let name = match &basis.brought_into {
                Some(into) => into.clone(),
                None => project_branch(git, &main).await.map_err(failed)?,
            };
            return Ok(Compared {
                against: Against {
                    kind: "brought".to_owned(),
                    name,
                    base: from.clone(),
                    head: brought.clone(),
                    tree: None,
                },
                from,
                to: Some(brought.clone()),
                folder: main,
                number,
                carried: basis.carried.clone(),
            });
        }
        // What it is compared with: the merge base with its target, or where it began.
        let landed = basis
            .before_first_landing
            .clone()
            .filter(|_| whole && basis.feature);
        let target = match (&landed, &basis.into) {
            (Some(was), _) => {
                let on = match &basis.first_landed_on {
                    Some(on) => on.clone(),
                    None => project_branch(git, &main).await.map_err(failed)?,
                };
                Some((was.clone(), "before-landing", on))
            }
            (None, Some(into)) if !basis.feature => into
                .branch
                .as_ref()
                .map(|into| (format!("refs/heads/{into}"), "target", into.clone())),
            _ => checked_out(git, &main)
                .await
                .map_err(failed)?
                .map(|reference| {
                    let name = reference
                        .strip_prefix("refs/heads/")
                        .unwrap_or(&reference)
                        .to_owned();
                    (reference, "target", name)
                }),
        };
        let mut found = None;
        // Where nothing could be compared, the branch that was tried says what could not be.
        let tried = target
            .as_ref()
            .map_or_else(|| PROJECTS_BRANCH.to_owned(), |(_, _, name)| name.clone());
        if let Some((target, kind, name)) = target {
            if let Some(target) = commit(git, &main, &target).await.map_err(failed)? {
                let said = git
                    .ask(&main, &["merge-base", &target, &tip])
                    .await
                    .map_err(failed)?;
                match said.code {
                    0 => found = Some((said.out.trim().to_owned(), kind, name)),
                    // No history in common.
                    1 => {}
                    _ => return Err(failed(git::Failed(said.err))),
                }
            }
        }
        let (from, kind, name) = found.unwrap_or((base.clone(), "began", tried));
        // The working tree, only where the folder is the copy's registered worktree on its
        // own branch.
        let copy = PathBuf::from(&folder);
        let tree = if basis.copy.removed_at.is_some() {
            Some("gone")
        } else if is_its_worktree(git, &main, &copy, &branch)
            .await
            .map_err(failed)?
        {
            None
        } else if listed(git, &main, &copy).await.map_err(failed)? {
            Some("moved")
        } else {
            Some("gone")
        };
        let (to, folder) = match tree {
            None => (None, copy),
            Some(_) => (Some(tip.clone()), main),
        };
        Ok(Compared {
            against: Against {
                kind: kind.to_owned(),
                name,
                base: from.clone(),
                head: tip,
                tree: tree.map(str::to_owned),
            },
            from,
            to,
            folder,
            number,
            carried: basis.carried.clone(),
        })
    }

    /// The `--raw` records of the comparison, of `paths` alone where some are given.
    async fn read(
        &self,
        git: Git<'_>,
        compared: &Compared,
        paths: &[String],
    ) -> Result<Vec<Record>, EngineError> {
        let mut args = vec![
            "--literal-pathspecs",
            "diff",
            "--raw",
            "-z",
            "--no-renames",
            "--no-ext-diff",
            "--abbrev=40",
        ];
        args.extend(compared.ends());
        args.push("--");
        args.extend(paths.iter().map(String::as_str));
        let said = git
            .ask(&compared.folder, &args)
            .await
            .map_err(|failed| self.unread_as(compared, &failed.0))?;
        if said.code != 0 {
            return Err(self.unread_as(compared, &said.err));
        }
        Ok(records(&said.out))
    }

    /// The new files git does not ignore, of `paths` alone where some are given.
    async fn new_files(
        &self,
        git: Git<'_>,
        compared: &Compared,
        paths: &[String],
    ) -> Result<Vec<String>, EngineError> {
        let mut args = vec![
            "--literal-pathspecs",
            "ls-files",
            "-o",
            "--exclude-standard",
            "-z",
            "--",
        ];
        args.extend(paths.iter().map(String::as_str));
        let said = git
            .names(&compared.folder, &args)
            .await
            .map_err(|failed| self.unread_as(compared, &failed.0))?;
        // A repository of its own is listed as a folder.
        Ok(said
            .into_iter()
            .map(|path| path.trim_end_matches('/').to_owned())
            .collect())
    }

    /// Logs git's words and refuses as `changes-unread`.
    fn unread_as(&self, compared: &Compared, said: &str) -> EngineError {
        self.seams.log.warn(&format!(
            "T-{}'s changes: {}",
            compared.number,
            said.trim_end()
        ));
        compared.unread()
    }

    /// The page's files, with git's counts, and whether a batch went uncounted.
    async fn counted(
        &self,
        git: Git<'_>,
        compared: &Compared,
        page: &[Listed],
    ) -> Result<Counted, EngineError> {
        let tracked: Vec<String> = page
            .iter()
            .filter(|file| !file.untracked)
            .map(|file| file.path.clone())
            .collect();
        let mut counts: BTreeMap<String, Option<(u64, u64)>> = BTreeMap::new();
        let mut unread = false;
        let batches =
            path_batches(&tracked).map_err(|failed| self.unread_as(compared, &failed.0))?;
        let mut uncommitted: Vec<String> = Vec::new();
        for batch in batches {
            let mut args = vec![
                "--literal-pathspecs",
                "diff",
                "--numstat",
                "-z",
                "--no-renames",
                "--no-ext-diff",
                "--no-textconv",
            ];
            args.extend(compared.ends());
            args.push("--");
            args.extend_from_slice(&batch);
            match git.ask(&compared.folder, &args).await {
                Ok(said) if said.code == 0 => counts.extend(numstat(&said.out)),
                Ok(said) => {
                    unread = true;
                    self.seams.log.warn(&format!(
                        "T-{}'s counts: {}",
                        compared.number,
                        said.err.trim_end()
                    ));
                }
                Err(failed) => {
                    unread = true;
                    self.seams
                        .log
                        .warn(&format!("T-{}'s counts: {}", compared.number, failed.0));
                }
            }
            // With a working tree: which of them differ from the branch's head.
            if compared.to.is_none() {
                let mut args = vec![
                    "--literal-pathspecs",
                    "diff",
                    "--raw",
                    "-z",
                    "--no-renames",
                    "--no-ext-diff",
                    "--abbrev=40",
                    compared.against.head.as_str(),
                    "--",
                ];
                args.extend_from_slice(&batch);
                let said = git
                    .ask(&compared.folder, &args)
                    .await
                    .map_err(|failed| self.unread_as(compared, &failed.0))?;
                if said.code != 0 {
                    return Err(self.unread_as(compared, &said.err));
                }
                uncommitted.extend(records(&said.out).into_iter().map(|record| record.path));
            }
        }
        let new: Vec<String> = page
            .iter()
            .filter(|file| file.untracked)
            .map(|file| file.path.clone())
            .collect();
        let root = compared.folder.clone();
        let new_counts = if new.is_empty() {
            BTreeMap::new()
        } else {
            carry::apart(&*self.seams.copies, move || Ok(count_new(&root, &new)))
                .await
                .unwrap_or_default()
        };
        let files = page
            .iter()
            .map(|file| {
                let (counted, binary) = if file.untracked {
                    match new_counts.get(&file.path) {
                        Some(Some(added)) => (Some((*added, 0)), false),
                        Some(None) => (None, true),
                        None => (None, false),
                    }
                } else {
                    match counts.get(&file.path) {
                        Some(Some(counted)) => (Some(*counted), false),
                        Some(None) => (None, true),
                        None => (None, false),
                    }
                };
                ChangedFile {
                    path: file.path.clone(),
                    status: file.status.to_owned(),
                    added: counted.map(|(added, _)| added),
                    removed: counted
                        .filter(|_| !file.untracked)
                        .map(|(_, removed)| removed),
                    binary,
                    uncommitted: file.untracked || uncommitted.contains(&file.path),
                    untracked: file.untracked,
                }
            })
            .collect();
        Ok(Counted { files, unread })
    }

    /// The whole diff of a file git tracks on either side: its sizes read first, and no diff
    /// run where a side is over the bound.
    async fn tracked_diff(
        &self,
        git: Git<'_>,
        compared: &Compared,
        record: &Record,
    ) -> Result<Whole, EngineError> {
        let marker = format!(
            "{} {} {} {} {}",
            record.before_mode, record.after_mode, record.before_id, record.after_id, record.path
        );
        if record.before_mode == "160000" || record.after_mode == "160000" {
            return Ok(Whole::Binary(marker));
        }
        let size = |id: String| async move {
            if id == NO_OBJECT {
                return Ok(None);
            }
            let said = git
                .read(&compared.folder, &["cat-file", "-s", &id])
                .await
                .map_err(|failed| self.unread_as(compared, &failed.0))?;
            said.trim()
                .parse::<u64>()
                .map(Some)
                .map_err(|_| self.unread_as(compared, &said))
        };
        let before = match record.before_mode.as_str() {
            "000000" => None,
            _ => size(record.before_id.clone()).await?,
        };
        let after = match (record.after_mode.as_str(), &compared.to) {
            ("000000", _) => None,
            (_, Some(_)) => size(record.after_id.clone()).await?,
            (_, None) => {
                let file = compared.folder.join(&record.path);
                let seen = carry::apart(&*self.seams.copies, move || {
                    Ok(std::fs::symlink_metadata(file).ok())
                })
                .await
                .ok()
                .flatten();
                match seen {
                    Some(seen) if seen.is_dir() => return Ok(Whole::Binary(marker)),
                    Some(seen) => Some(seen.len()),
                    None => None,
                }
            }
        };
        if over(before) || over(after) {
            return Ok(Whole::TooLarge(TooLarge { before, after }));
        }
        let mut ends = compared.ends();
        ends.push("--");
        ends.push(record.path.as_str());
        let mut numstat_args = vec![
            "--literal-pathspecs",
            "diff",
            "--numstat",
            "-z",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
        ];
        numstat_args.extend_from_slice(&ends);
        let said = git
            .read(&compared.folder, &numstat_args)
            .await
            .map_err(|failed| self.unread_as(compared, &failed.0))?;
        if numstat(&said).get(&record.path) == Some(&None) {
            return Ok(Whole::Binary(marker));
        }
        let mut diff_args = vec![
            "-c",
            "core.quotePath=false",
            "--literal-pathspecs",
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "-U3",
        ];
        diff_args.extend_from_slice(&ends);
        let said = git
            .ask(&compared.folder, &diff_args)
            .await
            .map_err(|failed| self.unread_as(compared, &failed.0))?;
        if said.code != 0 {
            return Err(self.unread_as(compared, &said.err));
        }
        Ok(Whole::Text(said.out))
    }

    /// The diff of a new file not in git, written as git would: read by ConsensFlow from the
    /// file its path names and never through a link (section 4.2, one file, 5).
    async fn new_file_diff(&self, compared: &Compared, path: &str) -> Result<Whole, EngineError> {
        let (root, wanted) = (compared.folder.clone(), path.to_owned());
        let opened = carry::apart(&*self.seams.copies, move || {
            open_new(&root, &wanted, FILE_MOST)
        })
        .await
        .map_err(|said| self.unread_as(compared, &said))?;
        let marker = format!("new {path}");
        Ok(match opened {
            None => {
                return Err(EngineError::Refused(Refusal::with_status(
                    "unknown-change",
                    format!("{path} is not among T-{}'s changes", compared.number),
                    404,
                )))
            }
            Some(Opened::Other) => Whole::Binary(marker),
            Some(Opened::Link(to)) => Whole::Text(new_text(path, "120000", to.as_bytes())),
            Some(Opened::File { size, .. }) if size > FILE_MOST => Whole::TooLarge(TooLarge {
                before: None,
                after: Some(size),
            }),
            Some(Opened::File { bytes, .. }) if is_binary(&bytes) => Whole::Binary(marker),
            Some(Opened::File {
                bytes, executable, ..
            }) => Whole::Text(new_text(
                path,
                if executable { "100755" } else { "100644" },
                &bytes,
            )),
        })
    }
}

/// How a page names the project's branch where it is on none.
const PROJECTS_BRANCH: &str = "the project's branch";

/// The short name of the branch the project's folder has checked out, or
/// [`PROJECTS_BRANCH`] where it has none.
async fn project_branch(git: Git<'_>, main: &Path) -> Result<String, git::Failed> {
    Ok(checked_out(git, main).await?.map_or_else(
        || PROJECTS_BRANCH.to_owned(),
        |reference| {
            reference
                .strip_prefix("refs/heads/")
                .unwrap_or(&reference)
                .to_owned()
        },
    ))
}

/// Whether commit `older` is `newer` or one of its ancestors.
async fn ancestor(
    git: Git<'_>,
    main: &Path,
    older: &str,
    newer: &str,
) -> Result<bool, git::Failed> {
    let said = git
        .ask(main, &["merge-base", "--is-ancestor", older, newer])
        .await?;
    Ok(said.code == 0)
}

/// The page's files as git and ConsensFlow counted them.
struct Counted {
    files: Vec<ChangedFile>,
    unread: bool,
}

/// A whole diff, or why there is none.
enum Whole {
    Text(String),
    Binary(String),
    TooLarge(TooLarge),
}

fn unread(number: i64, from: &str, folder: &Path) -> EngineError {
    EngineError::Refused(Refusal::with_status(
        "changes-unread",
        format!(
            "T-{number}'s changes could not be read: there may be too many, or git did not answer in its time. Run git diff {from} in {}",
            folder.display()
        ),
        409,
    ))
}

fn over(size: Option<u64>) -> bool {
    size.is_some_and(|size| size > FILE_MOST)
}

/// The commit `name` names in `main`; none where it names none.
async fn commit(git: Git<'_>, main: &Path, name: &str) -> Result<Option<String>, git::Failed> {
    let object = format!("{name}^{{commit}}");
    let said = git
        .ask(main, &["rev-parse", "--verify", "--quiet", &object])
        .await?;
    match said.code {
        0 => Ok(Some(said.out.trim().to_owned())),
        1 => Ok(None),
        _ => Err(git::Failed(said.err)),
    }
}

/// Whether git lists `copy` as a worktree of `main`'s repository, not prunable, and it is a
/// folder: a copy on another branch than its own.
async fn listed(git: Git<'_>, main: &Path, copy: &Path) -> Result<bool, git::Failed> {
    let registered = git
        .names(main, &["worktree", "list", "--porcelain", "-z"])
        .await?;
    let (mut here, mut listed, mut prunable) = (false, false, false);
    for field in registered {
        if let Some(path) = field.strip_prefix("worktree ") {
            here = same_folder(Path::new(path), copy);
            listed |= here;
        } else if here && field.split(' ').next() == Some("prunable") {
            prunable = true;
        }
    }
    Ok(listed && !prunable && copy.is_dir())
}

/// Whether `path` is left out of Changes: a carried path, or one below a carried folder
/// (section 4.4). What is carried is the person's own settings, and a diff of one shows a token.
fn hidden(path: &str, carried: &[String]) -> bool {
    // A folder that does not tell case apart opens a carried file by any case of its name.
    let carried: Vec<String> = carried.iter().map(|path| path.to_lowercase()).collect();
    is_carried(&path.to_lowercase(), &carried)
}

/// The words of a `--raw` status letter.
fn status(letter: char) -> &'static str {
    match letter {
        'A' => "added",
        'D' => "deleted",
        'T' => "typechange",
        'U' => "unmerged",
        _ => "modified",
    }
}

/// The records of `git diff --raw -z` (`:<mode> <mode> <id> <id> <status>`, NUL, the path, NUL).
fn records(said: &str) -> Vec<Record> {
    let mut fields = said.split('\0');
    let mut found = Vec::new();
    while let Some(head) = fields.next() {
        let Some(head) = head.strip_prefix(':') else {
            continue;
        };
        let Some(path) = fields.next() else {
            break;
        };
        let parts: Vec<&str> = head.split(' ').collect();
        if parts.len() < 5 {
            continue;
        }
        found.push(Record {
            path: path.to_owned(),
            before_mode: parts[0].to_owned(),
            after_mode: parts[1].to_owned(),
            before_id: parts[2].to_owned(),
            after_id: parts[3].to_owned(),
            status: parts[4].chars().next().unwrap_or('M'),
        });
    }
    found
}

/// `git diff --numstat -z`: each path with its lines added and removed, none for a binary.
fn numstat(said: &str) -> BTreeMap<String, Option<(u64, u64)>> {
    said.split('\0')
        .filter_map(|record| {
            let mut fields = record.splitn(3, '\t');
            let (added, removed, path) = (fields.next()?, fields.next()?, fields.next()?);
            let counted = added.parse().ok().zip(removed.parse().ok());
            Some((path.to_owned(), counted))
        })
        .collect()
}

/// The page after `after`: carried paths and paths over [`PATH_MOST`] taken out and counted,
/// the rest in their bytes' order, [`PAGE_FILES`] and [`PAGE_PATH_BYTES`] at most.
fn page_of(listed: Vec<Listed>, carried: &[String], after: Option<&str>) -> Paged {
    let (mut carried_hidden, mut unlisted) = (0, 0);
    let mut kept: Vec<Listed> = Vec::new();
    for file in listed {
        if hidden(&file.path, carried) {
            carried_hidden += 1;
        } else if file.path.len() > PATH_MOST {
            unlisted += 1;
        } else {
            kept.push(file);
        }
    }
    kept.sort_by(|one, other| one.path.as_bytes().cmp(other.path.as_bytes()));
    kept.dedup_by(|one, other| one.path == other.path);
    let total = kept.len() as u64;
    let mut rest = kept
        .into_iter()
        .filter(|file| after.is_none_or(|after| file.path.as_bytes() > after.as_bytes()))
        .peekable();
    let (mut page, mut bytes) = (Vec::new(), 0);
    while let Some(file) = rest.peek() {
        if page.len() == PAGE_FILES
            || (!page.is_empty() && bytes + file.path.len() > PAGE_PATH_BYTES)
        {
            break;
        }
        bytes += file.path.len();
        page.extend(rest.next());
    }
    let next = match rest.peek() {
        Some(_) => page.last().map(|file: &Listed| file.path.clone()),
        None => None,
    };
    Paged {
        page,
        next,
        total,
        carried_hidden,
        unlisted,
    }
}

/// A path a page of changes may name, as it was sent: refused `invalid-path` where it is
/// empty or over [`PATH_MOST`] bytes, holds a NUL, begins with `/`, or has a part that is empty,
/// `.` or `..`; on Windows also where it holds a `\` or a `:`, which no path git lists there does.
pub(crate) fn valid_path(path: &str) -> Result<String, EngineError> {
    let parts_fine = path
        .split('/')
        .all(|part| !part.is_empty() && part != "." && part != "..");
    let windows_fine = !cfg!(windows) || !path.contains(['\\', ':']);
    if path.is_empty()
        || path.len() > PATH_MOST
        || path.contains('\0')
        || path.starts_with('/')
        || !parts_fine
        || !windows_fine
    {
        return Err(EngineError::Refused(Refusal::with_status(
            "invalid-path",
            "path is a file's path inside the copy, as a page of changes named it",
            400,
        )));
    }
    Ok(path.to_owned())
}

/// Binary as git tells it: a NUL in the first 8,000 bytes.
fn is_binary(bytes: &[u8]) -> bool {
    bytes.iter().take(BINARY_TEST).any(|byte| *byte == 0)
}

/// Whether `path` under `root` is reached through real folders alone: no link and, on
/// Windows, no reparse point at any part above it.
fn real_folders_above(root: &Path, path: &str) -> std::io::Result<bool> {
    let mut at = root.to_path_buf();
    let parts: Vec<&str> = path.split('/').collect();
    for part in &parts[..parts.len().saturating_sub(1)] {
        at.push(part);
        let seen = match std::fs::symlink_metadata(&at) {
            Ok(seen) => seen,
            // Gone since git listed it: no file of the copy's there.
            Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(cause) => return Err(cause),
        };
        if !seen.is_dir() || seen.file_type().is_symlink() || reparse_point(&seen) {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(windows)]
fn reparse_point(seen: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    seen.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn reparse_point(_: &std::fs::Metadata) -> bool {
    false
}

/// Opens the regular file `full`, refusing (`None`) one that is not the file `seen` was read
/// of: a path swapped for a link between the look and the open.
fn open_same(full: &Path, seen: &std::fs::Metadata) -> std::io::Result<Option<std::fs::File>> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(full)?;
    let opened = file.metadata()?;
    Ok(same_file(seen, &opened).then_some(file))
}

/// Whether the open file is the regular file the look saw.
#[cfg(unix)]
fn same_file(seen: &std::fs::Metadata, opened: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    opened.is_file() && seen.dev() == opened.dev() && seen.ino() == opened.ino()
}

/// Whether the open file is the regular file the look saw: opened as itself, no reparse point.
#[cfg(not(unix))]
fn same_file(seen: &std::fs::Metadata, opened: &std::fs::Metadata) -> bool {
    opened.is_file() && !reparse_point(opened) && seen.len() == opened.len()
}

/// The new file `path` under `root`, opened as [`Opened`] says; none where it is not there or
/// is reached through a link.
fn open_new(root: &Path, path: &str, most: u64) -> std::io::Result<Option<Opened>> {
    if !real_folders_above(root, path)? {
        return Ok(None);
    }
    let full = root.join(path);
    let seen = match std::fs::symlink_metadata(&full) {
        Ok(seen) => seen,
        Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(cause) => return Err(cause),
    };
    if seen.file_type().is_symlink() {
        let to = std::fs::read_link(&full)?;
        return Ok(Some(Opened::Link(to.to_string_lossy().replace('\\', "/"))));
    }
    if !seen.is_file() || reparse_point(&seen) {
        return Ok(Some(Opened::Other));
    }
    let Some(file) = open_same(&full, &seen)? else {
        return Ok(None);
    };
    let size = file.metadata()?.len();
    let executable = executable(&seen);
    let over = |size| {
        Ok(Some(Opened::File {
            bytes: Vec::new(),
            size,
            executable,
        }))
    };
    if size > most {
        return over(size);
    }
    let mut bytes = Vec::new();
    file.take(most + 1).read_to_end(&mut bytes)?;
    // Grown past the bound since its size was taken.
    if bytes.len() as u64 > most {
        return over(bytes.len() as u64);
    }
    Ok(Some(Opened::File {
        bytes,
        size,
        executable,
    }))
}

#[cfg(unix)]
fn executable(seen: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    seen.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn executable(_: &std::fs::Metadata) -> bool {
    false
}

/// The lines of each new file of `paths` under `root` that is a regular file of at most
/// [`COUNT_FILE_MOST`] with no NUL in its first bytes, until [`COUNT_PAGE_MOST`] is read; none
/// for a binary one; left out for any other.
fn count_new(root: &Path, paths: &[String]) -> BTreeMap<String, Option<u64>> {
    let mut counted = BTreeMap::new();
    let mut read = 0;
    for path in paths {
        let most = COUNT_FILE_MOST.min(COUNT_PAGE_MOST - read);
        let Ok(Some(Opened::File { bytes, size, .. })) = open_new(root, path, most) else {
            continue;
        };
        if size > COUNT_FILE_MOST || read + size > COUNT_PAGE_MOST {
            continue;
        }
        read += size;
        if is_binary(&bytes) {
            counted.insert(path.clone(), None);
            continue;
        }
        counted.insert(path.clone(), Some(lines(&bytes)));
    }
    counted
}

/// Lines as git counts them: a last line with no line break is one.
fn lines(bytes: &[u8]) -> u64 {
    let breaks = bytes.iter().filter(|byte| **byte == b'\n').count() as u64;
    breaks + u64::from(bytes.last().is_some_and(|last| *last != b'\n'))
}

/// A new file's diff, as git writes one: `new file`, `--- /dev/null`, `+++ b/<path>`, one hunk,
/// each line with `+`.
fn new_text(path: &str, mode: &str, bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut diff = format!(
        "diff --git a/{path} b/{path}\nnew file mode {mode}\n--- /dev/null\n+++ b/{path}\n"
    );
    let count = lines(bytes);
    if count == 0 {
        return diff;
    }
    if count == 1 {
        diff.push_str("@@ -0,0 +1 @@\n");
    } else {
        diff.push_str(&format!("@@ -0,0 +1,{count} @@\n"));
    }
    for line in text.split_inclusive('\n') {
        diff.push('+');
        diff.push_str(line);
    }
    if !text.ends_with('\n') {
        diff.push_str("\n\\ No newline at end of file\n");
    }
    diff
}

/// The part of `whole` from character `from`: [`HISTORY_PART`] characters at most, as
/// `history.part` counts them, and [`PARTS_MOST`] parts, then cut.
fn part_of(against: Against, whole: Whole, from: u64) -> ChangePart {
    let stamp_of = |what: &str| {
        Sha256::digest(what.as_bytes())
            .iter()
            .take(8)
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let empty = |stamp: String| ChangePart {
        against: against.clone(),
        stamp,
        text: None,
        from: 0,
        next: None,
        cut: None,
        binary: false,
        too_large: None,
    };
    let text = match whole {
        Whole::Binary(marker) => {
            return ChangePart {
                binary: true,
                ..empty(stamp_of(&format!("binary {marker}")))
            }
        }
        Whole::TooLarge(sizes) => {
            return ChangePart {
                too_large: Some(sizes.clone()),
                ..empty(stamp_of(&format!(
                    "too large {:?} {:?}",
                    sizes.before, sizes.after
                )))
            }
        }
        Whole::Text(text) => text,
    };
    let stamp = stamp_of(&text);
    let total = text.chars().count();
    let shown_most = PARTS_MOST * HISTORY_PART;
    let end_of_shown = total.min(shown_most);
    let start = usize::try_from(from)
        .unwrap_or(usize::MAX)
        .min(end_of_shown);
    let end = (start + HISTORY_PART).min(end_of_shown);
    let at = |chars: usize| {
        text.char_indices()
            .nth(chars)
            .map_or(text.len(), |(byte, _)| byte)
    };
    let shown = text[at(start)..at(end)].to_owned();
    let next = (end < end_of_shown).then_some(end as u64);
    let cut = (end == shown_most && total > shown_most).then_some(Cut {
        shown: shown_most as u64,
        total: total as u64,
    });
    ChangePart {
        text: Some(shown),
        from: start as u64,
        next,
        cut,
        ..empty(stamp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(path: &str) -> Listed {
        Listed {
            path: path.to_owned(),
            status: "added",
            untracked: false,
        }
    }

    fn against() -> Against {
        Against {
            kind: "target".to_owned(),
            name: "main".to_owned(),
            base: "a".repeat(40),
            head: "b".repeat(40),
            tree: None,
        }
    }

    #[test]
    fn a_page_holds_500_files_at_most_in_their_bytes_order_and_goes_on_after_its_last() {
        let files: Vec<Listed> = (0..1_201)
            .rev()
            .map(|n| listed(&format!("f{n:05}")))
            .collect();
        let first = page_of(files.clone(), &[], None);
        assert_eq!(first.page.len(), PAGE_FILES);
        assert_eq!(first.total, 1_201);
        assert_eq!(first.page[0].path, "f00000");
        assert_eq!(first.next.as_deref(), Some("f00499"));
        let second = page_of(files.clone(), &[], first.next.as_deref());
        assert_eq!(second.page[0].path, "f00500");
        let last = page_of(files, &[], Some("f01000"));
        assert_eq!(last.page.len(), 200);
        assert_eq!(last.next, None, "the last page says no next");
    }

    #[test]
    fn a_page_holds_256_kib_of_paths_at_most_and_one_file_at_least() {
        let long = |n: usize| listed(&format!("{n:03}{}", "x".repeat(997)));
        let files: Vec<Listed> = (0..400).map(long).collect();
        let page = page_of(files, &[], None);
        assert_eq!(
            page.page.len(),
            PAGE_PATH_BYTES / 1000,
            "262 paths of 1,000 bytes"
        );
        assert!(page.next.is_some());
        let one = page_of(vec![listed(&"y".repeat(PATH_MOST))], &[], None);
        assert_eq!(one.page.len(), 1);
    }

    #[test]
    fn carried_paths_and_paths_over_4096_bytes_are_counted_and_left_out() {
        let files = vec![
            listed(".mcp.json"),
            listed(".claude/settings.local.json"),
            listed(".pi/agent/x.json"),
            listed("src/a.rs"),
            listed(&"z".repeat(PATH_MOST + 1)),
        ];
        let carried = vec![
            ".mcp.json".to_owned(),
            ".claude/settings.local.json".to_owned(),
            ".pi".to_owned(),
        ];
        let page = page_of(files, &carried, None);
        assert_eq!(
            page.page
                .iter()
                .map(|file| file.path.as_str())
                .collect::<Vec<_>>(),
            ["src/a.rs"]
        );
        assert_eq!((page.total, page.carried_hidden, page.unlisted), (1, 3, 1));
    }

    #[test]
    fn a_path_that_steps_out_or_is_no_relative_path_is_refused() {
        for path in [
            "",
            "/etc/passwd",
            "..",
            "../x",
            "a/../../x",
            "a//b",
            "./a",
            "a/.",
            "a\0b",
            "a/",
        ] {
            let refused = valid_path(path).expect_err(path).refusal();
            assert_eq!(
                (refused.code, refused.status),
                ("invalid-path", 400),
                "{path:?}"
            );
        }
        assert!(valid_path(&"x".repeat(PATH_MOST + 1)).is_err());
        for path in ["-rf", "src/a b.rs", "naïve/файл.txt", "..x", "x.."] {
            assert_eq!(valid_path(path).unwrap(), path);
        }
        if cfg!(windows) {
            for path in ["C:/x", "a\\..\\..\\x", "\\\\server\\share"] {
                assert!(valid_path(path).is_err(), "{path:?}");
            }
        }
    }

    #[test]
    fn a_part_counts_characters_not_bytes_and_ends_at_32_parts_with_cut() {
        // Astral characters: four bytes each in UTF-8, two units in UTF-16.
        let text: String = "😀".repeat(HISTORY_PART + 10);
        let first = part_of(against(), Whole::Text(text.clone()), 0);
        assert_eq!(first.text.as_ref().unwrap().chars().count(), HISTORY_PART);
        assert_eq!(first.next, Some(HISTORY_PART as u64));
        let second = part_of(against(), Whole::Text(text.clone()), first.next.unwrap());
        assert_eq!(second.text.as_deref(), Some("😀".repeat(10).as_str()));
        assert_eq!((second.next, &second.cut), (None, &None));
        assert_eq!(first.stamp, second.stamp, "one diff, one stamp");
        assert_eq!(first.stamp.len(), 16);

        let long = "ab\n".repeat(PARTS_MOST * HISTORY_PART / 3 + 100);
        let total = long.chars().count() as u64;
        let last_from = ((PARTS_MOST - 1) * HISTORY_PART) as u64;
        let last = part_of(against(), Whole::Text(long), last_from);
        assert_eq!(last.next, None, "no part after the 32nd");
        assert_eq!(
            last.cut,
            Some(Cut {
                shown: (PARTS_MOST * HISTORY_PART) as u64,
                total
            })
        );
        let mid = part_of(against(), Whole::Text("x".repeat(3 * HISTORY_PART)), 0);
        assert_eq!(mid.cut, None);
    }

    #[test]
    fn a_new_file_is_written_as_git_writes_one() {
        assert_eq!(
            new_text("a b.txt", "100644", b"one\ntwo\n"),
            "diff --git a/a b.txt b/a b.txt\nnew file mode 100644\n--- /dev/null\n+++ b/a b.txt\n@@ -0,0 +1,2 @@\n+one\n+two\n"
        );
        assert_eq!(
            new_text("l", "120000", b"../outside"),
            "diff --git a/l b/l\nnew file mode 120000\n--- /dev/null\n+++ b/l\n@@ -0,0 +1 @@\n+../outside\n\\ No newline at end of file\n"
        );
        assert_eq!(
            new_text("crlf", "100644", b"a\r\nb\r\n"),
            "diff --git a/crlf b/crlf\nnew file mode 100644\n--- /dev/null\n+++ b/crlf\n@@ -0,0 +1,2 @@\n+a\r\n+b\r\n"
        );
        assert_eq!(lines(b""), 0);
        assert_eq!(lines(b"x"), 1);
    }

    #[test]
    fn raw_and_numstat_records_are_read_with_paths_that_hold_anything_but_a_nul() {
        let id = |c: char| c.to_string().repeat(40);
        let raw = format!(
            ":100644 100644 {} {} M\0sp ace/naïve\ttab.rs\0:000000 100644 {} {} A\0new\0",
            id('a'),
            id('b'),
            id('0'),
            id('c')
        );
        let found = records(&raw);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].path, "sp ace/naïve\ttab.rs");
        assert_eq!(
            (found[1].status, found[1].before_mode.as_str()),
            ('A', "000000")
        );
        let counts = numstat("3\t1\tsp ace/a\tb\0-\t-\tbin\0");
        assert_eq!(counts["sp ace/a\tb"], Some((3, 1)));
        assert_eq!(counts["bin"], None);
    }

    /// A new file over the bound is not read: its size is all that is taken (section 4.2, 5).
    #[test]
    fn a_new_file_over_the_bound_is_not_read() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("big.txt"), "x".repeat(100)).unwrap();
        let Some(Opened::File { bytes, size, .. }) = open_new(dir.path(), "big.txt", 10).unwrap()
        else {
            panic!("a file");
        };
        assert_eq!(
            (bytes.len(), size),
            (0, 100),
            "nothing read of a file over the bound"
        );
        let Some(Opened::File { bytes, size, .. }) = open_new(dir.path(), "big.txt", 100).unwrap()
        else {
            panic!("a file");
        };
        assert_eq!((bytes.len(), size), (100, 100));
    }

    /// A new file whose folder went since git listed it is no change of the copy's: no
    /// refusal that git could not be read.
    #[test]
    fn a_new_file_whose_folder_went_is_not_there() {
        let dir = tempfile::tempdir().unwrap();
        assert!(open_new(dir.path(), "gone/new.txt", FILE_MOST)
            .unwrap()
            .is_none());
        assert!(open_new(dir.path(), "new.txt", FILE_MOST)
            .unwrap()
            .is_none());
    }

    /// A path swapped for a link between the look and the open is refused, not read (the
    /// step's review, 24b's fourth row).
    #[cfg(unix)]
    #[test]
    fn a_path_swapped_for_a_link_between_the_look_and_the_open_is_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let (file, outside) = (dir.path().join("new.txt"), dir.path().join("outside.txt"));
        std::fs::write(&file, "mine\n").unwrap();
        std::fs::write(&outside, "a secret\n").unwrap();
        let seen = std::fs::symlink_metadata(&file).unwrap();
        assert!(
            open_same(&file, &seen).unwrap().is_some(),
            "the file itself opens"
        );
        std::fs::remove_file(&file).unwrap();
        std::os::unix::fs::symlink(&outside, &file).unwrap();
        assert!(
            open_same(&file, &seen).unwrap().is_none(),
            "the link's file is not the one looked at"
        );
    }
}
