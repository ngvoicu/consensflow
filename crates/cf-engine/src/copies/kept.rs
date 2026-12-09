//! What git says of a kept copy (leads step 24a, `[LEAD-38]`): the facts a row of Project
//! settings opens on (`copy.look`), and the checks a Remove makes before anything is deleted.
//! Both read the one function here ([`refusals`]), so no check is written twice: the look gets
//! every refusal, the Remove the first. Nothing here writes, and the look takes no turn of the
//! project: what it meets midway it answers as it saw it, and Remove decides again under the
//! turn.

use std::fs;
use std::path::{Component, Path, PathBuf};

use cf_ledger::{Carried, CopyRow, LedgerError};
use cf_proto::copies::{Because, CopyLook, LookTarget, Paths};

use super::accept::{checked_out, named, same_folder, under_way};
use super::carry::{apart, hash, is_carried_link};
use super::project_folder;
use crate::dispatcher::Dispatcher;
use crate::git::{self, Git};
use crate::seams::EngineError;

/// A refusal of a Remove: its code and its words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct No {
    pub(super) kind: &'static str,
    pub(super) words: String,
}

impl No {
    pub(super) fn new(kind: &'static str, words: impl Into<String>) -> Self {
        Self {
            kind,
            words: words.into(),
        }
    }

    pub(super) fn refused(self) -> EngineError {
        EngineError::Refused(cf_base::refusal::Refusal::with_status(
            self.kind, self.words, 409,
        ))
    }
}

/// Git could not be read: the look's and the Remove's refusal.
pub(super) fn unread(number: i64) -> No {
    No::new(
        "git-failed",
        format!("T-{number}'s copy could not be read: git did not answer. Nothing was removed"),
    )
}

/// What `git worktree list` says of a folder.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Listed {
    pub(super) listed: bool,
    pub(super) prunable: bool,
    pub(super) locked: bool,
}

impl Listed {
    /// Git no longer has it as a worktree.
    pub(super) fn gone(self) -> bool {
        !self.listed || self.prunable
    }
}

/// What `git worktree list --porcelain -z`, run in the project's folder `main`, says of `folder`.
pub(super) async fn listed(
    git: Git<'_>,
    main: &Path,
    folder: &Path,
) -> Result<Listed, git::Failed> {
    let fields = git
        .names(main, &["worktree", "list", "--porcelain", "-z"])
        .await?;
    let mut found = Listed::default();
    let mut here = false;
    for field in fields {
        if let Some(path) = field.strip_prefix("worktree ") {
            here = same_folder(Path::new(path), folder);
            found.listed |= here;
        } else if here {
            match field.split(' ').next() {
                Some("prunable") => found.prunable = true,
                Some("locked") => found.locked = true,
                _ => {}
            }
        }
    }
    Ok(found)
}

/// One record of `git status --porcelain=v2 -z --ignored=matching`, as a Remove reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Record {
    /// A tracked path changed, staged or not, or an unmerged one.
    Changed(String),
    /// A new file, or a repository of its own (a trailing `/`).
    New(String),
    /// An ignored file, or an ignored folder as one line (a trailing `/`).
    Ignored(String),
}

/// The records of a status, `!` ones too: the reader of its own a Remove has, so that
/// [`super::accept::entries`], which drops them, is not changed.
pub(super) fn records(said: &str) -> Vec<Record> {
    let mut fields = said.split('\0').filter(|field| !field.is_empty());
    let mut found = Vec::new();
    while let Some(field) = fields.next() {
        let (kind, rest) = field.split_once(' ').unwrap_or((field, ""));
        match kind {
            "1" => found.push(Record::Changed(
                rest.splitn(8, ' ').nth(7).unwrap_or_default().to_owned(),
            )),
            "2" => {
                found.push(Record::Changed(
                    rest.splitn(9, ' ').nth(8).unwrap_or_default().to_owned(),
                ));
                // A rename's other path is a field of its own.
                if let Some(original) = fields.next() {
                    found.push(Record::Changed(original.to_owned()));
                }
            }
            "u" => found.push(Record::Changed(
                rest.splitn(10, ' ').nth(9).unwrap_or_default().to_owned(),
            )),
            "?" => found.push(Record::New(rest.to_owned())),
            "!" => found.push(Record::Ignored(rest.to_owned())),
            _ => {}
        }
    }
    found
}

/// The paths a status shows, as a Remove sorts them.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct Status {
    /// Tracked changes, unmerged paths, new files that were not carried in.
    pub(super) uncommitted: Vec<String>,
    /// Carried files that are no longer what was carried.
    pub(super) carried_changed: Vec<String>,
    /// Carried files as they were carried, which a Remove deletes itself.
    pub(super) carried_goes: Vec<String>,
    /// What goes with the folder: ignored files, and ignored folders as one line.
    pub(super) ignored: Vec<String>,
}

/// Whether every folder from `copy` down to `path` (`path` itself where `whole`) is a real
/// folder: a directory, no link, and on Windows no reparse point of any kind; else the first
/// part that fails, and why ([`Way::Missing`] where a part is not there).
pub(crate) fn real_folders(copy: &Path, path: &Path, whole: bool) -> Result<(), Way> {
    let parts: Vec<Component> = path.components().collect();
    let mut at = copy.to_path_buf();
    let upto = if whole {
        parts.len()
    } else {
        parts.len().saturating_sub(1)
    };
    // The copy's own folder is the first part judged.
    for part in std::iter::once(None).chain(parts.iter().take(upto).map(Some)) {
        if let Some(part) = part {
            if !matches!(part, Component::Normal(_)) {
                return Err(Way::NotAFolder);
            }
            at.push(part);
        }
        let Ok(found) = at.symlink_metadata() else {
            return Err(Way::Missing);
        };
        if found.file_type().is_symlink() || reparse_point(&found) {
            return Err(Way::Link);
        }
        if !found.is_dir() {
            return Err(Way::NotAFolder);
        }
    }
    Ok(())
}

/// Why a way down a copy is not one of real folders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Way {
    Missing,
    Link,
    NotAFolder,
}

/// Whether `found`, read without following, is a folder of its own: no link, no reparse point.
pub(super) fn real_dir(found: &fs::Metadata) -> bool {
    found.is_dir() && !found.file_type().is_symlink() && !reparse_point(found)
}

#[cfg(windows)]
fn reparse_point(found: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    /// `FILE_ATTRIBUTE_REPARSE_POINT`: a junction, a link, a mount point or any other.
    const REPARSE_POINT: u32 = 0x400;
    found.file_attributes() & REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn reparse_point(_: &fs::Metadata) -> bool {
    false
}

/// Whether the new file `path` of `copy` is a carried file as it was carried: its exact path on
/// the row, its folders the copy's own, and a regular file whose bytes hash to the row's, or the
/// link carrying the project's own would make now.
pub(super) fn unchanged_carried(main: &Path, copy: &Path, path: &str, carried: &Carried) -> bool {
    if real_folders(copy, Path::new(path), false).is_err() {
        return false;
    }
    let at = copy.join(path);
    let Ok(found) = at.symlink_metadata() else {
        return false;
    };
    if found.file_type().is_symlink() {
        return is_carried_link(main, copy, path);
    }
    if reparse_point(&found) || !found.is_file() {
        return false;
    }
    carried
        .sha256
        .as_deref()
        .is_some_and(|sha| hash(&at).as_deref() == Some(sha))
}

/// The status of `copy` sorted for a Remove: what is not committed, what was carried and
/// changed, what was carried and goes, and what is ignored.
pub(super) async fn status(
    git: Git<'_>,
    main: &Path,
    copy: &Path,
    carried: &[Carried],
) -> Result<Status, git::Failed> {
    let said = git
        .ask(
            copy,
            &[
                "status",
                "--porcelain=v2",
                "-z",
                "--untracked-files=all",
                "--ignored=matching",
            ],
        )
        .await?;
    if said.code != 0 {
        return Err(git::Failed(said.err));
    }
    let mut found = Status::default();
    let mut new = Vec::new();
    for record in records(&said.out) {
        match record {
            Record::Changed(path) => found.uncommitted.push(path),
            Record::Ignored(path) => found.ignored.push(path),
            Record::New(path) => new.push(path),
        }
    }
    let (main, copy, carried) = (main.to_path_buf(), copy.to_path_buf(), carried.to_vec());
    // Hashed off the engine's thread: a carried file may be large.
    let sorted = super::carry::apart(git.host(), move || {
        let mut sorted = Vec::new();
        for path in new {
            let on_row = carried.iter().find(|file| file.path == path);
            let kind = match on_row {
                _ if path.ends_with('/') => 0,
                None => 0,
                Some(file) if unchanged_carried(&main, &copy, &path, file) => 2,
                Some(_) => 1,
            };
            sorted.push((kind, path));
        }
        Ok(sorted)
    })
    .await
    .map_err(git::Failed)?;
    for (kind, path) in sorted {
        match kind {
            0 => found.uncommitted.push(path),
            1 => found.carried_changed.push(path),
            _ => found.carried_goes.push(path),
        }
    }
    Ok(found)
}

/// The tracked files of `copy` a flag of the index hides from status: skip-worktree (`S`) or
/// assume-unchanged (a lower-case tag).
pub(super) async fn flagged(git: Git<'_>, copy: &Path) -> Result<Vec<String>, git::Failed> {
    let fields = git.names(copy, &["ls-files", "-v", "-z"]).await?;
    Ok(fields
        .into_iter()
        .filter_map(|field| {
            let (tag, path) = field.split_once(' ')?;
            let flagged = tag == "S" || tag.chars().all(|c| c.is_ascii_lowercase());
            flagged.then(|| path.to_owned())
        })
        .collect())
}

/// The most entries a search for links reads; a copy with more is refused, never taken.
pub(super) const LINKS_WALK_MOST: usize = 500_000;

/// The most links a refusal names; past them it says there are more.
const LINKS_NAMED: usize = 10;

/// What a search of a copy for links and junctions found (Windows: git 2.52 followed a junction
/// below an ignored folder and deleted what it led to, T-2672).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) enum Links {
    /// None anywhere in the copy, every entry read.
    #[default]
    None,
    /// Their paths, relative and in `/`, the first ten; `more` where the search stopped at them.
    Found { paths: Vec<String>, more: bool },
    /// The search could not read the copy whole: why.
    Unread(&'static str),
}

/// Every link, junction and other reparse point in `folder`, at any depth, ignored folders too:
/// none is followed. Fail closed: a folder or an entry that cannot be read, or more than `most`
/// entries, is [`Links::Unread`], never [`Links::None`]. It stops once it has named ten.
pub(super) fn links_in(folder: &Path, most: usize) -> Links {
    let mut paths = Vec::new();
    let mut read = 0usize;
    let mut todo = vec![folder.to_path_buf()];
    while let Some(at) = todo.pop() {
        let Ok(entries) = fs::read_dir(&at) else {
            return Links::Unread("a folder in it could not be read");
        };
        for entry in entries {
            let Ok(entry) = entry else {
                return Links::Unread("a folder in it could not be read");
            };
            read += 1;
            if read > most {
                return Links::Unread("it holds too many files to search");
            }
            let path = entry.path();
            // Read as the entry itself, never followed; on Windows from what the folder's
            // listing already holds, so no second call for each entry.
            let Ok(found) = entry.metadata() else {
                return Links::Unread("an entry in it could not be read");
            };
            if found.file_type().is_symlink() || reparse_point(&found) {
                paths.push(
                    path.strip_prefix(folder)
                        .unwrap_or(&path)
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
                if paths.len() > LINKS_NAMED {
                    paths.sort();
                    paths.truncate(LINKS_NAMED);
                    return Links::Found { paths, more: true };
                }
            } else if found.is_dir() {
                todo.push(path);
            }
        }
    }
    if paths.is_empty() {
        return Links::None;
    }
    paths.sort();
    Links::Found { paths, more: false }
}

/// The first part of each path, once each, sorted: the copy's own folders or files that hold
/// the links, which the person deletes.
fn tops(paths: &[String]) -> Vec<&str> {
    let mut tops: Vec<&str> = paths
        .iter()
        .filter_map(|path| path.split('/').next())
        .collect();
    tops.sort_unstable();
    tops.dedup();
    tops
}

/// What the person deletes: the copy's own folders that hold the links found, and where the
/// search named only the first ten, any other that holds one.
fn deleted(paths: &[String], more: bool) -> String {
    let mut names = tops(paths);
    if more {
        names.push("any other folder that holds one");
    }
    and_list(&names)
}

/// `a`, `a and b`, `a, b and c`.
fn and_list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The refusal what a search for links found gives, where it gives one.
pub(super) fn links_refusal(n: i64, folder: &str, links: &Links) -> Option<No> {
    match links {
        Links::None => None,
        Links::Found { paths, more } => Some(No::new(
            "copy-holds-links",
            format!(
                "T-{n}'s copy holds links or junctions ({}{}); on Windows, git can follow them and delete what they point to. Delete {} in {folder} with File Explorer, not with PowerShell 5.1's Remove-Item -Recurse, which can follow junctions; then press Remove again. Nothing was removed",
                paths.join(", "),
                if *more { ", …" } else { "" },
                deleted(paths, *more),
            ),
        )),
        Links::Unread(why) => Some(No::new(
            "folder-unread",
            format!(
                "T-{n}'s copy could not be searched whole for links or junctions ({why}); on Windows, git can follow them and delete what they point to. Nothing was removed"
            ),
        )),
    }
}

/// What git says of a copy's folder, read in the project's folder `main` and in the folder.
#[derive(Debug, Clone, Default)]
pub(super) struct Seen {
    pub(super) there: bool,
    pub(super) listed: Listed,
    /// Listed, not prunable, there, of the project's repository, its top the folder.
    pub(super) registered: bool,
    pub(super) on_branch: bool,
    /// Read only where there and registered.
    pub(super) mid: Option<&'static str>,
    pub(super) status: Option<Status>,
    /// Searched only on Windows, and only where `status` was read.
    pub(super) links: Links,
}

impl Seen {
    /// Neither there nor git's worktree: a Remove only marks the row.
    pub(super) fn gone(&self) -> bool {
        !self.there && self.listed.gone()
    }
}

/// What git says of `row`'s folder now; the status read where `deep` and the folder is its
/// registered worktree.
pub(super) async fn see(
    git: Git<'_>,
    main: &Path,
    row: &CopyRow,
    deep: bool,
) -> Result<Seen, git::Failed> {
    let folder = PathBuf::from(row.folder.as_deref().unwrap_or_default());
    let there = folder
        .symlink_metadata()
        .is_ok_and(|found| found.is_dir() && !found.file_type().is_symlink());
    let listed = listed(git, main, &folder).await?;
    let mut seen = Seen {
        there,
        listed,
        ..Seen::default()
    };
    if !there || listed.gone() {
        return Ok(seen);
    }
    let common = |folder: &Path| {
        let folder = folder.to_path_buf();
        async move {
            git.ask(
                &folder,
                &["rev-parse", "--path-format=absolute", "--git-common-dir"],
            )
            .await
        }
    };
    let (main_common, copy_common) = (common(main).await?, common(&folder).await?);
    let top = git.ask(&folder, &["rev-parse", "--show-toplevel"]).await?;
    seen.registered = main_common.code == 0
        && copy_common.code == 0
        && same_folder(
            Path::new(main_common.out.trim_end()),
            Path::new(copy_common.out.trim_end()),
        )
        && top.code == 0
        && same_folder(Path::new(top.out.trim_end()), &folder);
    if !seen.registered {
        return Ok(seen);
    }
    let full = format!("refs/heads/{}", row.branch.as_deref().unwrap_or_default());
    seen.on_branch = checked_out(git, &folder).await?.as_deref() == Some(full.as_str());
    seen.mid = under_way(git, &folder).await?;
    if deep {
        seen.status = Some(status(git, main, &folder, &row.carried).await?);
    }
    Ok(seen)
}

/// Every refusal of the engine's a Remove of `row` meets in what was seen, in its order (steps
/// 3 and 5 to 8 of the contract's section 3.3): `open` are the handles with a window of it
/// open or opening. None where the folder is gone.
pub(super) fn refusals(row: &CopyRow, open: &[String], seen: &Seen) -> Vec<No> {
    let n = row.task_number;
    let folder = row.folder.as_deref().unwrap_or_default();
    let branch = row.branch.as_deref().unwrap_or_default();
    let mut found = Vec::new();
    // 3: no window of it.
    if let Some(first) = open.first() {
        let words = match open.len() {
            1 => format!(
                "@{first} has a window open in T-{n}'s copy: end its session, then remove it"
            ),
            more => format!(
                "@{first} and {} more have a window open in T-{n}'s copy: end their sessions, then remove it",
                more - 1
            ),
        };
        found.push(No::new("window-open", words));
    }
    // 4: gone, which is not refused.
    if seen.gone() {
        return found;
    }
    // 5: its registered worktree, on its own branch.
    if !(seen.there && !seen.listed.gone() && seen.registered && seen.on_branch) {
        found.push(No::new(
            "copy-moved",
            format!(
                "T-{n}'s copy at {folder} is not on its branch {branch}, or is not its worktree any more: nothing was removed. Put it back on {branch}, or remove it yourself with git"
            ),
        ));
        return found;
    }
    // 6: no worktree lock.
    if seen.listed.locked {
        found.push(No::new(
            "worktree-locked",
            format!(
                "T-{n}'s copy is locked (git worktree lock): unlock it, then remove it. Nothing was removed"
            ),
        ));
    }
    // 7: no operation under way.
    if let Some(what) = seen.mid {
        found.push(No::new(
            "copy-mid-operation",
            format!(
                "T-{n}'s copy is in the middle of a {what}: finish it there, then remove it. Nothing was removed"
            ),
        ));
    }
    // 8: nothing but unchanged carried files.
    if let Some(status) = &seen.status {
        if !status.uncommitted.is_empty() {
            found.push(No::new(
                "files-not-committed",
                format!(
                    "T-{n}'s copy has work that is not committed ({}): commit it or delete it in {folder}, then remove it. Nothing was removed",
                    named(&status.uncommitted)
                ),
            ));
        }
        if !status.carried_changed.is_empty() {
            found.push(No::new(
                "carried-changed",
                format!(
                    "T-{n}'s copy has files ConsensFlow carried into it that were changed since ({}): keep what you need of them, delete them in {folder}, then remove it. Nothing was removed",
                    named(&status.carried_changed)
                ),
            ));
        }
    }
    // 8b: on Windows, no link or junction anywhere in it.
    found.extend(links_refusal(n, folder, &seen.links));
    found
}

fn because(error: &LedgerError) -> Because {
    match error {
        LedgerError::Refused(refusal) => Because {
            kind: refusal.code.to_owned(),
            words: refusal.message.clone(),
        },
        other => Because {
            kind: "ledger".to_owned(),
            words: other.to_string(),
        },
    }
}

fn some_paths(paths: &[String]) -> Option<Paths> {
    (!paths.is_empty()).then(|| Paths::of(paths))
}

impl Dispatcher {
    /// On Windows, every link and junction in the copy `seen` read whole, searched off the
    /// engine's thread; elsewhere, and where git's status was not read, none is searched.
    pub(super) async fn links_of(&self, row: &CopyRow, seen: &Seen) -> Links {
        if !cfg!(windows) || seen.status.is_none() {
            return Links::None;
        }
        let folder = PathBuf::from(row.folder.as_deref().unwrap_or_default());
        apart(&*self.seams.copies, move || {
            Ok(links_in(&folder, LINKS_WALK_MOST))
        })
        .await
        .unwrap_or(Links::Unread("the search did not end"))
    }

    /// The handles of `copy`'s windows that are open or opening now (D13): every participant
    /// whose copy it is, departed ones too, with a window or an operation in flight.
    pub(super) fn open_windows_of(&self, copy: i64) -> Result<Vec<String>, EngineError> {
        let windows = self.seams.ledger.borrow().copy_windows(copy)?;
        let protected = self.retirement_protected(None);
        Ok(windows
            .into_iter()
            .filter(|(id, _)| protected.contains(id))
            .map(|(_, handle)| handle)
            .collect())
    }

    /// What git says of copy `copy` of `project` now, and every refusal its Remove would give
    /// (`copy.look`). Read only: no turn, no write. Refused `unknown-copy`, and `git-failed`
    /// where git did not answer.
    pub async fn copy_look(&self, project: i64, copy: i64) -> Result<CopyLook, EngineError> {
        let found = self.known_project(project)?;
        let (kept, ledger_says) = {
            let ledger = self.seams.ledger.borrow();
            let kept = ledger.kept_copy(project, copy)?;
            let says = ledger.remove_refusals(project, copy)?;
            (kept, says)
        };
        let row = &kept.row;
        let n = row.task_number;
        let main = project_folder(&found);
        let git = Git::new(&*self.seams.copies);
        let mut seen = see(git, &main, row, true)
            .await
            .map_err(|_| unread(n).refused())?;
        seen.links = self.links_of(row, &seen).await;
        let open = self.open_windows_of(row.id)?;
        let mut look = CopyLook {
            copy: kept.view.clone(),
            there: seen.there,
            registered: seen.registered,
            gone: seen.gone(),
            on_branch: seen.on_branch,
            locked: seen.listed.locked,
            mid_operation: seen.mid.map(str::to_owned),
            windows: open.clone(),
            target: None,
            not_in: None,
            uncommitted: None,
            carried_changed: None,
            carried_goes: None,
            ignored: None,
            flagged: None,
            removable: false,
            because: ledger_says.iter().map(because).collect(),
        };
        if let Some(status) = &seen.status {
            look.uncommitted = some_paths(&status.uncommitted);
            look.carried_changed = some_paths(&status.carried_changed);
            look.carried_goes =
                (!status.carried_goes.is_empty()).then_some(status.carried_goes.len());
            look.ignored = some_paths(&status.ignored);
            let folder = PathBuf::from(row.folder.as_deref().unwrap_or_default());
            let hidden = flagged(git, &folder)
                .await
                .map_err(|_| unread(n).refused())?;
            look.flagged = some_paths(&hidden);
        }
        // The branch its commits are counted against, and how many are not in it: read in the
        // project's folder, so a copy whose folder is gone is counted too.
        let target = match row.into_copy_id {
            Some(into) => {
                let feature = self.seams.ledger.borrow().copy(into)?;
                feature.branch.map(|branch| LookTarget {
                    name: branch,
                    task: Some(feature.task_number),
                })
            }
            None => checked_out(git, &main)
                .await
                .map_err(|_| unread(n).refused())?
                .map(|full| LookTarget {
                    name: full.trim_start_matches("refs/heads/").to_owned(),
                    task: None,
                }),
        };
        if let (Some(target), Some(branch)) = (&target, row.branch.as_deref()) {
            let range = format!("refs/heads/{}..refs/heads/{branch}", target.name);
            let counted = git
                .ask(&main, &["rev-list", "--count", &range])
                .await
                .map_err(|_| unread(n).refused())?;
            if counted.code == 0 {
                look.not_in = counted.out.trim().parse().ok();
            }
        }
        look.target = target;
        look.because
            .extend(refusals(row, &open, &seen).into_iter().map(|no| Because {
                kind: no.kind.to_owned(),
                words: no.words,
            }));
        look.removable = look.because.is_empty();
        Ok(look)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_search_for_links_finds_them_at_any_depth_and_follows_none() {
        use std::os::unix::fs::symlink;

        let copy = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(outside.path().join("deep/link-below")).unwrap();
        std::fs::create_dir_all(copy.path().join("node_modules/.pnpm/pkg")).unwrap();
        std::fs::write(copy.path().join("README.md"), "x").unwrap();
        assert_eq!(links_in(copy.path(), LINKS_WALK_MOST), Links::None);
        symlink(outside.path(), copy.path().join("node_modules/linked-out")).unwrap();
        symlink("README.md", copy.path().join("readme-link")).unwrap();
        // Below the link, outside the copy: never reached, so never named.
        symlink("/", outside.path().join("deep/link-below/root")).unwrap();
        assert_eq!(
            links_in(copy.path(), LINKS_WALK_MOST),
            Links::Found {
                paths: vec![
                    "node_modules/linked-out".to_owned(),
                    "readme-link".to_owned()
                ],
                more: false
            }
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_search_names_ten_links_and_says_there_are_more() {
        let copy = tempfile::tempdir().unwrap();
        for n in 0..12 {
            std::os::unix::fs::symlink("x", copy.path().join(format!("l{n:02}"))).unwrap();
        }
        let Links::Found { paths, more } = links_in(copy.path(), LINKS_WALK_MOST) else {
            panic!("found none");
        };
        assert_eq!(paths.len(), 10);
        assert!(more);
    }

    #[test]
    fn a_search_that_cannot_read_the_copy_whole_never_says_none() {
        let copy = tempfile::tempdir().unwrap();
        for n in 0..5 {
            std::fs::create_dir_all(copy.path().join(format!("d{n}/e"))).unwrap();
        }
        assert!(matches!(links_in(copy.path(), 4), Links::Unread(_)));
        assert!(matches!(
            links_in(&copy.path().join("not-there"), LINKS_WALK_MOST),
            Links::Unread(_)
        ));
    }

    /// A folder of the copy that cannot be listed is `folder-unread`, never "no link".
    #[cfg(unix)]
    #[test]
    fn a_folder_in_the_copy_that_cannot_be_read_is_unread() {
        use std::os::unix::fs::PermissionsExt;

        let copy = tempfile::tempdir().unwrap();
        let shut = copy.path().join("node_modules");
        std::fs::create_dir_all(shut.join("pkg")).unwrap();
        std::fs::set_permissions(&shut, fs::Permissions::from_mode(0o000)).unwrap();
        let readable = fs::read_dir(&shut).is_ok();
        let found = links_in(copy.path(), LINKS_WALK_MOST);
        std::fs::set_permissions(&shut, fs::Permissions::from_mode(0o755)).unwrap();
        if readable {
            // Run as root: every folder reads.
            return;
        }
        assert_eq!(found, Links::Unread("a folder in it could not be read"));
        let no = links_refusal(4, "/c/T-4", &found).unwrap();
        assert_eq!(no.kind, "folder-unread");
    }

    #[test]
    fn links_refuse_a_remove_in_their_own_words_and_none_refuse_nothing() {
        assert_eq!(links_refusal(4, "C:/c/T-4", &Links::None), None);
        let found = Links::Found {
            paths: vec!["node_modules/linked-out".to_owned(), "out".to_owned()],
            more: true,
        };
        let no = links_refusal(4, "C:/c/T-4", &found).unwrap();
        assert_eq!(no.kind, "copy-holds-links");
        assert_eq!(
            no.words,
            "T-4's copy holds links or junctions (node_modules/linked-out, out, …); on Windows, git can follow them and delete what they point to. Delete node_modules, out and any other folder that holds one in C:/c/T-4 with File Explorer, not with PowerShell 5.1's Remove-Item -Recurse, which can follow junctions; then press Remove again. Nothing was removed"
        );
        // Several links below one folder name it once.
        let pnpm = Links::Found {
            paths: vec![
                "node_modules/.pnpm/a/node_modules/b".to_owned(),
                "node_modules/linked-out".to_owned(),
            ],
            more: false,
        };
        let no = links_refusal(4, "C:/c/T-4", &pnpm).unwrap();
        assert_eq!(
            no.words,
            "T-4's copy holds links or junctions (node_modules/.pnpm/a/node_modules/b, node_modules/linked-out); on Windows, git can follow them and delete what they point to. Delete node_modules in C:/c/T-4 with File Explorer, not with PowerShell 5.1's Remove-Item -Recurse, which can follow junctions; then press Remove again. Nothing was removed"
        );
        assert_eq!(and_list(&["a", "b", "c"]), "a, b and c");
        let unread =
            links_refusal(4, "C:/c/T-4", &Links::Unread("an entry could not be read")).unwrap();
        assert_eq!(unread.kind, "folder-unread");
        assert_eq!(
            unread.words,
            "T-4's copy could not be searched whole for links or junctions (an entry could not be read); on Windows, git can follow them and delete what they point to. Nothing was removed"
        );
    }

    #[test]
    fn a_status_is_read_record_by_record_ignored_ones_too() {
        let said = "1 .M N... 100644 100644 100644 a a src/a.rs\0\
                    2 R. N... 100644 100644 100644 a a R100 new.rs\0old.rs\0\
                    u UU N... 100644 100644 100644 100644 a b c both.rs\0\
                    ? notes.txt\0\
                    ? vendor/\0\
                    ! node_modules/\0\
                    ! x.log\0";
        assert_eq!(
            records(said),
            vec![
                Record::Changed("src/a.rs".into()),
                Record::Changed("new.rs".into()),
                Record::Changed("old.rs".into()),
                Record::Changed("both.rs".into()),
                Record::New("notes.txt".into()),
                Record::New("vendor/".into()),
                Record::Ignored("node_modules/".into()),
                Record::Ignored("x.log".into()),
            ]
        );
    }

    #[test]
    fn a_path_with_spaces_is_read_whole() {
        assert_eq!(
            records("1 M. N... 100644 100644 100644 a b my file.txt\0! a b/\0"),
            vec![
                Record::Changed("my file.txt".into()),
                Record::Ignored("a b/".into())
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_way_down_a_copy_is_of_real_folders_only() {
        let dir = tempfile::tempdir().unwrap();
        let copy = dir.path();
        fs::create_dir_all(copy.join("a/b")).unwrap();
        fs::write(copy.join("a/file"), "x").unwrap();
        std::os::unix::fs::symlink(copy.join("a"), copy.join("link")).unwrap();
        assert_eq!(real_folders(copy, Path::new("a/b"), true), Ok(()));
        assert_eq!(real_folders(copy, Path::new("a/b/new"), false), Ok(()));
        assert_eq!(
            real_folders(copy, Path::new("link/b"), true),
            Err(Way::Link)
        );
        assert_eq!(real_folders(copy, Path::new("link"), true), Err(Way::Link));
        assert_eq!(
            real_folders(copy, Path::new("a/file/x"), true),
            Err(Way::NotAFolder)
        );
        assert_eq!(
            real_folders(copy, Path::new("a/none/x"), true),
            Err(Way::Missing)
        );
        assert_eq!(
            real_folders(copy, Path::new("a/../a"), true),
            Err(Way::NotAFolder)
        );
    }
}
