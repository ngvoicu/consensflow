//! A task's accept that brings its copy's work in (D1a's C12, decision 26, with its target a
//! parameter: leads step 19). The target is a feature's worktree, for a task under a feature,
//! or the project's folder, for one under none: one machine, one set of checks, two targets.
//! The copy takes the target's branch in first, so the target only ever fast-forwards; every
//! check is made before git is asked to change the target, and what git refuses after them is
//! reported as git left it, never undone. No refusal carries git's or a hook's words: its kind
//! and the paths ConsensFlow read itself (decision 28).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use cf_base::refusal::Refusal;
use cf_ledger::{AcceptPlan, Bring, Brought, Seen, TaskView};

use super::project_folder;
use crate::dispatcher::Dispatcher;
use crate::git::{self, Git};
use crate::seams::EngineError;

/// Where a copy's work is brought: the project's folder, or a feature's worktree.
pub(crate) struct Target {
    pub(crate) folder: PathBuf,
    /// The feature's copy; none: the project's folder.
    pub(crate) copy: Option<i64>,
    /// The feature's branch, which its worktree must have checked out.
    pub(crate) branch: Option<String>,
    /// How a refusal names it: "T-9's branch" or "the project's branch".
    pub(crate) name: String,
}

impl Target {
    fn kind(&self, what: &'static str) -> &'static str {
        match (self.copy.is_some(), what) {
            (true, "mid-operation") => "target-mid-operation",
            (true, _) => "target-moved",
            (false, "mid-operation") => "project-mid-operation",
            (false, _) => "project-moved",
        }
    }
}

/// An accept refused: its kind and its words, and what git said, for the log alone.
#[derive(Debug)]
pub(crate) struct Refused {
    pub(crate) kind: &'static str,
    pub(crate) words: String,
    pub(crate) said: String,
}

pub(super) fn refused(kind: &'static str, words: impl Into<String>) -> Refused {
    Refused {
        kind,
        words: words.into(),
        said: String::new(),
    }
}

/// Bound the encoded Windows command line, including conservative quoting space.
pub(super) fn path_batches(paths: &[String]) -> Result<Vec<Vec<&str>>, git::Failed> {
    const MAX_PATH_UNITS: usize = 20_000;
    let mut batches: Vec<Vec<&str>> = Vec::new();
    let mut batch = Vec::new();
    let mut units = 0;
    for path in paths {
        // Windows quoting can double backslashes and quotes. Reserve the rest of the
        // command line for the executable, fixed arguments, and their quoting.
        let size = path
            .encode_utf16()
            .count()
            .saturating_mul(2)
            .saturating_add(3);
        if size > MAX_PATH_UNITS {
            return Err(git::Failed("a path is too long to pass to git".into()));
        }
        if units + size > MAX_PATH_UNITS {
            batches.push(std::mem::take(&mut batch));
            units = 0;
        }
        batch.push(path.as_str());
        units += size;
    }
    if !batch.is_empty() {
        batches.push(batch);
    }
    Ok(batches)
}

/// The same carried-path check is used by a task accept and a feature landing.
pub(super) async fn carried_changes(
    git: Git<'_>,
    folder: &Path,
    base: &str,
    head: &str,
    paths: &[String],
) -> Result<(bool, Vec<String>), git::Failed> {
    let batches = path_batches(paths)?;
    let range = format!("{base}..{head}");
    let mut touched = false;
    let mut held = Vec::new();
    for batch in batches {
        let mut history = vec![
            "--literal-pathspecs",
            "rev-list",
            "--full-history",
            range.as_str(),
            "--",
        ];
        history.extend_from_slice(&batch);
        touched |= !git.read(folder, &history).await?.is_empty();
        let mut tree = vec![
            "--literal-pathspecs",
            "ls-tree",
            "-r",
            "--name-only",
            "-z",
            head,
            "--",
        ];
        tree.extend_from_slice(&batch);
        held.extend(git.names(folder, &tree).await?);
    }
    Ok((touched, held))
}

/// Git could not answer: the accept stops, nothing changed by ConsensFlow.
fn unread(number: i64) -> impl Fn(git::Failed) -> Refused {
    move |git::Failed(said)| {
        Refused {
        kind: "git-failed",
        words: format!(
            "T-{number}'s work could not be brought in: git could not be read. Nothing was changed; T-{number} stays as it was"
        ),
        said,
    }
    }
}

/// What was brought: the commit that is in the target's branch, and that branch.
pub(crate) struct In {
    pub(crate) head: String,
    pub(crate) branch: String,
}

/// The operations git can be in the middle of, as the files that say so.
const UNDER_WAY: [&str; 7] = [
    "MERGE_HEAD",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
    "BISECT_LOG",
    "rebase-merge",
    "rebase-apply",
    "sequencer",
];

/// The paths a refusal names, the first ten and how many more.
pub(super) fn named(paths: &[String]) -> String {
    let mut words = paths
        .iter()
        .take(10)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if paths.len() > 10 {
        words.push_str(&format!(" and {} more", paths.len() - 10));
    }
    words
}

/// Whether `path` is a carried path or below a carried folder.
pub(super) fn is_carried(path: &str, carried: &[String]) -> bool {
    carried.iter().any(|carried| {
        let carried = carried.trim_end_matches('/');
        path == carried || path.starts_with(&format!("{carried}/"))
    })
}

/// Whether two paths are one folder, as the system names them where both are there.
pub(super) fn same_folder(one: &Path, other: &Path) -> bool {
    match (std::fs::canonicalize(one), std::fs::canonicalize(other)) {
        (Ok(one), Ok(other)) => one == other,
        _ => one == other,
    }
}

/// An entry of `git status --porcelain=v2 -z`, as the leftover commit reads it.
#[derive(Debug, PartialEq)]
pub(super) enum Entry {
    /// A tracked path: its staged and its working tree's change (`.` none), whether it is a
    /// submodule or a link to one (mode 160000).
    Tracked {
        path: String,
        original: Option<String>,
        staged: char,
        changed: char,
        repository: bool,
    },
    Unmerged(String),
    Untracked(String),
}

pub(super) fn entries(said: &str) -> Vec<Entry> {
    let mut fields = said.split('\0').filter(|field| !field.is_empty());
    let mut found = Vec::new();
    while let Some(field) = fields.next() {
        let mut words = field.splitn(2, ' ');
        let kind = words.next().unwrap_or_default();
        let rest = words.next().unwrap_or_default();
        match kind {
            "1" | "2" => {
                // XY sub mH mI mW hH hI [Xscore] path
                let take = if kind == "1" { 7 } else { 8 };
                let parts: Vec<&str> = rest.splitn(take + 1, ' ').collect();
                let xy: Vec<char> = parts.first().unwrap_or(&"..").chars().collect();
                let sub = parts.get(1).copied().unwrap_or("N...");
                let modes = parts.get(2..5).unwrap_or_default();
                let path = parts.get(take).copied().unwrap_or_default().to_owned();
                // A rename's other path is a separate NUL-delimited field.
                let original = (kind == "2").then(|| fields.next().unwrap_or_default().to_owned());
                found.push(Entry::Tracked {
                    path,
                    original,
                    staged: xy.first().copied().unwrap_or('.'),
                    changed: xy.get(1).copied().unwrap_or('.'),
                    repository: sub.starts_with('S') || modes.contains(&"160000"),
                });
            }
            "u" => {
                let path = rest.splitn(10, ' ').nth(9).unwrap_or_default().to_owned();
                found.push(Entry::Unmerged(path));
            }
            "?" => found.push(Entry::Untracked(rest.to_owned())),
            _ => {}
        }
    }
    found
}

/// The bring-in: steps a to h of D1a decision 26, `into` the target. `main` is the project's
/// folder, where the copies are registered.
pub(crate) async fn bring_in(
    git: Git<'_>,
    main: &Path,
    plan: &Bring,
    into: &Target,
) -> Result<In, Refused> {
    let number = plan.number;
    let unread = unread(number);
    let (Some(folder), Some(branch)) = (plan.copy.folder.as_deref(), plan.copy.branch.as_deref())
    else {
        return Err(refused(
            "copy-moved",
            format!("T-{number}'s copy was never made: nothing to bring in"),
        ));
    };
    let copy = PathBuf::from(folder);
    let moved = || {
        refused(
            "copy-moved",
            format!(
                "T-{number}'s copy at {folder} is not on its branch {branch}, or is not its worktree any more: put it back on {branch}, then accept again. Nothing was changed"
            ),
        )
    };
    // a: the copy is its registered worktree, on its own branch, in no operation.
    let full = format!("refs/heads/{branch}");
    if !is_its_worktree(git, main, &copy, branch)
        .await
        .map_err(&unread)?
    {
        return Err(moved());
    }
    if let Some(what) = under_way(git, &copy).await.map_err(&unread)? {
        return Err(refused(
            "copy-mid-operation",
            format!(
                "T-{number}'s copy is in the middle of a {what}: finish it there, then accept again. Nothing was changed"
            ),
        ));
    }
    // c, asked before anything is written: the target has a branch checked out, is in no operation, is not sparse.
    let target = &into.folder;
    let Some(b) = checked_out(git, target).await.map_err(&unread)? else {
        return Err(refused(
            "no-branch",
            format!(
                "{}'s folder {} has no branch checked out: check one out there, then accept T-{number} again. Nothing was changed",
                into.name,
                target.display()
            ),
        ));
    };
    if let Some(want) = &into.branch {
        if b != format!("refs/heads/{want}") {
            return Err(refused(
                into.kind("moved"),
                format!(
                    "{}'s folder {} is on {} and not on {want}: check {want} out there, then accept T-{number} again. Nothing was changed",
                    into.name,
                    target.display(),
                    b.trim_start_matches("refs/heads/")
                ),
            ));
        }
    }
    if let Some(branch) = &into.branch {
        if !is_its_worktree(git, main, target, branch)
            .await
            .map_err(&unread)?
        {
            return Err(refused(
                into.kind("moved"),
                format!("{} at {} is not its registered worktree on {branch}: put it back before accepting T-{number}. Nothing was changed", into.name, target.display()),
            ));
        }
    }
    if let Some(what) = under_way(git, target).await.map_err(&unread)? {
        return Err(refused(
            into.kind("mid-operation"),
            format!(
                "{}'s folder {} is in the middle of a {what}: finish it there, then accept T-{number} again. Nothing was changed",
                into.name,
                target.display()
            ),
        ));
    }
    let sparse = git
        .ask(target, &["config", "--bool", "core.sparseCheckout"])
        .await
        .map_err(&unread)?;
    if sparse.out.trim() == "true" {
        return Err(refused(
            into.kind("mid-operation"),
            format!(
                "{}'s folder {} has a sparse checkout: ConsensFlow brings no work into one. Nothing was changed",
                into.name,
                target.display()
            ),
        ));
    }
    let short = b.trim_start_matches("refs/heads/").to_owned();
    let h = git
        .read(target, &["rev-parse", &b])
        .await
        .map_err(&unread)?;
    path_batches(&plan.carried).map_err(|_| {
        refused(
            "carried-path-too-long",
            format!("T-{number}'s carried path exceeds the Git command-line budget. Nothing was changed"),
        )
    })?;
    // b: what the member left uncommitted is committed on the copy's branch.
    leftovers(git, &copy, plan).await?;
    let x = git
        .read(&copy, &["rev-parse", &full])
        .await
        .map_err(&unread)?;
    // d: X in H already: nothing to merge.
    let already_in_target = git
        .yes(&copy, &["merge-base", "--is-ancestor", &x, &h])
        .await
        .map_err(&unread)?;
    let candidate = if already_in_target {
        x.clone()
    } else {
        // e: the target's branch is merged into the copy, tried first.
        if !git
            .yes(&copy, &["merge-base", "--is-ancestor", &h, &x])
            .await
            .map_err(&unread)?
        {
            merge_target_in(git, &copy, &x, &h, number, &into.name).await?;
        }
        // f: the candidate, by the branch's name.
        let candidate = git
            .read(&copy, &["rev-parse", &full])
            .await
            .map_err(&unread)?;
        if checked_out(git, &copy).await.map_err(&unread)?.as_deref() != Some(full.as_str()) {
            return Err(moved());
        }
        let parents = git
            .read(&copy, &["rev-list", "--parents", "-n", "1", &candidate])
            .await
            .map_err(&unread)?;
        let parents: Vec<&str> = parents.split_whitespace().skip(1).collect();
        let whole = candidate == x || parents == [x.as_str(), h.as_str()];
        if !whole {
            return Err(moved());
        }
        candidate
    };
    // f: no commit B would gain touches a carried path, and the candidate's tree holds none.
    if !plan.carried.is_empty() {
        let (touched, held) = carried_changes(git, &copy, &h, &candidate, &plan.carried)
            .await
            .map_err(&unread)?;
        if touched || !held.is_empty() {
            let mut paths = held;
            if paths.is_empty() {
                paths.clone_from(&plan.carried);
            }
            return Err(refused(
                "carried-in-branch",
                format!(
                    "T-{number}'s branch {branch} has commits of files ConsensFlow carried into its copy ({}): they never go into {}. Take them out of its history there, then accept again. Nothing was brought in",
                    named(&paths),
                    into.name
                ),
            ));
        }
    }
    // Leftover commits can run hooks, including ones that move the destination worktree.
    if let Some(branch) = &into.branch {
        if !is_its_worktree(git, main, target, branch)
            .await
            .map_err(&unread)?
        {
            return Err(refused(into.kind("moved"), format!("{} is no longer its registered worktree: accept T-{number} again. Nothing was brought in", into.name)));
        }
    }
    if !already_in_target {
        let action = format!("consensflow-accept:{}", uuid::Uuid::new_v4().simple());
        super::reflog::establish_base(git, main, &short, &h, &action)
            .await
            .map_err(|failed| Refused {
                kind: "git-failed",
                words: format!("T-{number}'s accept could not establish its reflog proof. Nothing was brought in"),
                said: failed.0,
            })?;
        if let Some(branch) = &into.branch {
            if !is_its_worktree(git, main, target, branch)
                .await
                .map_err(&unread)?
            {
                return Err(refused(into.kind("moved"), format!("{} is no longer its registered worktree: accept T-{number} again. Nothing was brought in", into.name)));
            }
        }
        // g: the target's branch is still checked out and still at H; then the fast-forward.
        let now = checked_out(git, target).await.map_err(&unread)?;
        let at = git
            .read(target, &["rev-parse", &b])
            .await
            .map_err(&unread)?;
        let source_at_merge = git
            .read(&copy, &["rev-parse", &full])
            .await
            .map_err(&unread)?;
        if now.as_deref() != Some(b.as_str()) || at != h || source_at_merge != candidate {
            return Err(refused(
                into.kind("moved"),
                format!(
                    "{} moved while T-{number}'s work was being brought in: accept T-{number} again. Nothing was changed in its folder",
                    into.name
                ),
            ));
        }
        let merged = git
            .marked_merge(target, &candidate, &action)
            .await
            .map_err(|failed| Refused {
                kind: "not-brought",
                words: format!("git may have changed {} while accepting T-{number}; its outcome could not be verified and nothing was recorded. Nothing was undone", into.name),
                said: failed.0,
            })?;
        let proven = super::reflog::proves(git, main, &short, &h, &candidate, &action).await.map_err(|failed| Refused {
            kind: "not-brought",
            words: format!("git may have changed {} while accepting T-{number}; its reflog could not be read, so nothing was recorded. Nothing was undone", into.name),
            said: failed.0,
        })?;
        if !proven && merged.code == 0 {
            return Err(refused("not-brought", format!("git changed a branch or checkout while accepting T-{number}, but {} has no matching reflog transition. Nothing was recorded; inspect the folder as git left it", into.name)));
        }
        if merged.code != 0 {
            return Err(git_refused(git, target, &h, &candidate, number, into).await);
        }
    }
    // h: the candidate is in B, by the name read at c.
    if !git
        .yes(main, &["merge-base", "--is-ancestor", &candidate, &b])
        .await
        .map_err(&unread)?
    {
        return Err(refused(
            "not-brought",
            format!(
                "T-{number}'s work, at {}, is not in {short}: the folder {} was switched while git ran. It is on T-{number}'s branch {branch}; T-{number} stays as it was",
                &candidate[..candidate.len().min(12)],
                target.display()
            ),
        ));
    }
    Ok(In {
        head: candidate,
        branch: short,
    })
}

/// Whether `copy` is a worktree `main`'s repository has registered and not prunable, whose top
/// is the folder itself, with `branch` checked out.
pub(super) async fn is_its_worktree(
    git: Git<'_>,
    main: &Path,
    copy: &Path,
    branch: &str,
) -> Result<bool, git::Failed> {
    let registered = git
        .names(main, &["worktree", "list", "--porcelain", "-z"])
        .await?;
    let mut listed = false;
    let mut prunable = false;
    let mut here = false;
    for field in registered {
        if let Some(path) = field.strip_prefix("worktree ") {
            here = same_folder(Path::new(path), copy);
            listed |= here;
        } else if here && field.split(' ').next() == Some("prunable") {
            prunable = true;
        }
    }
    if !listed || prunable || !copy.is_dir() {
        return Ok(false);
    }
    let main_common = git
        .read(
            main,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )
        .await?;
    let copy_common = git
        .ask(
            copy,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )
        .await?;
    if copy_common.code != 0
        || !same_folder(
            Path::new(&main_common),
            Path::new(copy_common.out.trim_end()),
        )
    {
        return Ok(false);
    }
    let top = git.ask(copy, &["rev-parse", "--show-toplevel"]).await?;
    if top.code != 0 || !same_folder(Path::new(top.out.trim_end()), copy) {
        return Ok(false);
    }
    let full = format!("refs/heads/{branch}");
    Ok(checked_out(git, copy).await?.as_deref() == Some(full.as_str()))
}

/// The reference checked out in `folder`; none: no branch.
pub(super) async fn checked_out(
    git: Git<'_>,
    folder: &Path,
) -> Result<Option<String>, git::Failed> {
    let said = git.ask(folder, &["symbolic-ref", "-q", "HEAD"]).await?;
    Ok(match said.code {
        0 => Some(said.out.trim_end().to_owned()),
        1 => None,
        _ => return Err(git::Failed(said.err)),
    })
}

/// The operation `folder` is in the middle of, as a refusal names it.
pub(super) async fn under_way(
    git: Git<'_>,
    folder: &Path,
) -> Result<Option<&'static str>, git::Failed> {
    let mut args = vec!["rev-parse"];
    for file in UNDER_WAY {
        args.push("--git-path");
        args.push(file);
    }
    let said = git.read(folder, &args).await?;
    for (line, file) in said.lines().zip(UNDER_WAY) {
        let path = Path::new(line);
        let path = if path.is_absolute() {
            path.to_path_buf()
        } else {
            folder.join(path)
        };
        if path.exists() {
            return Ok(Some(match file {
                "MERGE_HEAD" => "merge",
                "CHERRY_PICK_HEAD" => "cherry-pick",
                "REVERT_HEAD" => "revert",
                "BISECT_LOG" => "bisect",
                "sequencer" => "sequence of picks",
                _ => "rebase",
            }));
        }
    }
    Ok(None)
}

/// Step b, D1a decision 27: the leftover commit, made only in the plain case.
async fn leftovers(git: Git<'_>, copy: &Path, plan: &Bring) -> Result<(), Refused> {
    let number = plan.number;
    let unread = unread(number);
    let status = git
        .ask(
            copy,
            &["status", "--porcelain=v2", "-z", "--untracked-files=all"],
        )
        .await
        .map_err(&unread)?;
    if status.code != 0 {
        return Err(unread(git::Failed(status.err)));
    }
    let flags = git
        .names(copy, &["ls-files", "-v", "-z"])
        .await
        .map_err(&unread)?;
    let mut need_you: Vec<String> = Vec::new();
    let mut stage: Vec<String> = Vec::new();
    let mut staged_paths = BTreeSet::new();
    let mut working_paths = BTreeSet::new();
    for entry in entries(&status.out) {
        match entry {
            Entry::Unmerged(path) => need_you.push(path),
            Entry::Tracked {
                path,
                original,
                staged,
                changed,
                repository,
            } => {
                for name in std::iter::once(&path).chain(original.iter()) {
                    if staged != '.' {
                        staged_paths.insert(name.clone());
                    }
                    if changed != '.' {
                        working_paths.insert(name.clone());
                    }
                }
                // A staged file changed again, or a carried file staged, a commit would
                // take half of or carry: it is the person's.
                let half = changed != '.' || is_carried(&path, &plan.carried);
                if repository || (staged != '.' && half) {
                    need_you.push(path);
                } else if changed != '.' && !is_carried(&path, &plan.carried) {
                    stage.push(path);
                }
            }
            Entry::Untracked(path) => {
                working_paths.insert(path.clone());
                // A folder git shows whole is a repository of its own.
                if path.ends_with('/') {
                    need_you.push(path);
                } else if !is_carried(&path, &plan.carried) {
                    stage.push(path);
                }
            }
        }
    }
    need_you.extend(staged_paths.intersection(&working_paths).cloned());
    for field in flags {
        let mut words = field.splitn(2, ' ');
        let tag = words.next().unwrap_or_default();
        let path = words.next().unwrap_or_default();
        let flagged = tag == "S" || tag.chars().all(|c| c.is_ascii_lowercase());
        if flagged || (tag == "H" && is_carried(path, &plan.carried)) {
            need_you.push(path.to_owned());
        }
    }
    if !need_you.is_empty() {
        need_you.sort();
        need_you.dedup();
        return Err(refused(
            "leftovers-need-you",
            format!(
                "T-{number}'s copy has work ConsensFlow does not commit for it ({}): its member commits it, or you do in {}, then accept again. Nothing was changed",
                named(&need_you),
                copy.display()
            ),
        ));
    }
    let groups = path_batches(&stage).map_err(|_| {
        refused(
            "leftover-path-too-long",
            format!("T-{number}'s leftover path exceeds the Git command-line budget. Nothing was changed"),
        )
    })?;
    for group in groups {
        let mut args = vec!["--literal-pathspecs", "add", "--"];
        args.extend(group.iter().copied());
        let added = git.change(copy, &args).await.map_err(&unread)?;
        if added.code != 0 {
            return Err(Refused {
                kind: "leftovers-need-you",
                words: format!(
                    "T-{number}'s work left in its copy could not be staged ({}): commit it there, then accept again",
                    named(&group.iter().map(|path| (*path).to_owned()).collect::<Vec<_>>())
                ),
                said: added.err,
            });
        }
    }
    let staged = git
        .ask(copy, &["diff", "--cached", "--quiet"])
        .await
        .map_err(&unread)?;
    if staged.code == 0 {
        return Ok(());
    }
    let message = format!("T-{number}: {}", plan.title);
    let committed = git
        .change(copy, &["commit", "-q", "-m", &message])
        .await
        .map_err(&unread)?;
    if committed.code != 0 {
        return Err(Refused {
            kind: "leftovers-need-you",
            words: format!(
                "T-{number}'s work left in its copy could not be committed: commit it in {}, then accept again",
                copy.display()
            ),
            said: committed.err,
        });
    }
    Ok(())
}

/// Step e: the trial, then the merge of the target's head into the copy.
async fn merge_target_in(
    git: Git<'_>,
    copy: &Path,
    x: &str,
    h: &str,
    number: i64,
    name: &str,
) -> Result<(), Refused> {
    let unread = unread(number);
    let trial = git
        .ask(
            copy,
            &["merge-tree", "--write-tree", "--name-only", "-z", x, h],
        )
        .await
        .map_err(&unread)?;
    match trial.code {
        0 => {}
        1 => {
            let files: Vec<String> = trial
                .out
                .split('\0')
                .skip(1)
                .take_while(|field| !field.is_empty())
                .map(str::to_owned)
                .collect();
            return Err(refused(
                "merge-conflict",
                format!(
                    "T-{number}'s work conflicts with {name} in {}: reopen T-{number} with \"merge {name} into your copy and mend it\", then accept again. Nothing was changed",
                    named(&files)
                ),
            ));
        }
        _ => return Err(unread(git::Failed(trial.err))),
    }
    let merged = git
        .change(
            copy,
            &[
                "merge",
                "--no-edit",
                "--no-overwrite-ignore",
                "--no-autostash",
                h,
            ],
        )
        .await
        .map_err(&unread)?;
    if merged.code != 0 {
        return Err(Refused {
            kind: "merge-conflict",
            words: format!(
                "{name} could not be merged into T-{number}'s copy at {}: it is left as git left it. Mend it there, then accept again",
                copy.display()
            ),
            said: merged.err,
        });
    }
    Ok(())
}

/// What git's refusal of the target's fast-forward left, as ConsensFlow reads it: the files in
/// the way among the ones the candidate changes, how many files the folder shows changed, and
/// whether a lock file is there. Nothing is undone.
async fn git_refused(
    git: Git<'_>,
    target: &Path,
    h: &str,
    candidate: &str,
    number: i64,
    into: &Target,
) -> Refused {
    let left = left_by_git(git, target, h, candidate).await;
    let way = if left.in_the_way.is_empty() {
        String::new()
    } else {
        format!(" Files in the way there: {}.", named(&left.in_the_way))
    };
    Refused {
        kind: "git-refused",
        words: format!(
            "git did not bring T-{number}'s work into {}: its folder {} shows {} files changed{}, as git left it, and nothing was undone.{way} T-{number} stays done: mend the folder, then accept again",
            into.name,
            target.display(),
            left.shown,
            if left.lock { " and a lock file" } else { "" }
        ),
        said: String::from("the fast-forward was refused"),
    }
}

/// What git's refusal of a fast-forward of `target` from `h` to `candidate` left, as
/// ConsensFlow reads it.
pub(super) struct Left {
    /// How many files the folder shows changed, untracked or ignored.
    pub(super) shown: usize,
    /// Those of them that the fast-forward changes.
    pub(super) in_the_way: Vec<String>,
    /// Whether git's index lock is there.
    pub(super) lock: bool,
}

pub(super) async fn left_by_git(git: Git<'_>, target: &Path, h: &str, candidate: &str) -> Left {
    let changes = git
        .names(target, &["diff", "--name-only", "-z", h, candidate])
        .await
        .unwrap_or_default();
    let status = git
        .ask(
            target,
            &[
                "status",
                "--porcelain=v2",
                "-z",
                "--untracked-files=all",
                "--ignored",
            ],
        )
        .await
        .map(|said| said.out)
        .unwrap_or_default();
    let mut shown = Vec::new();
    for field in status.split('\0').filter(|field| !field.is_empty()) {
        let path = match field.split(' ').next() {
            Some("?" | "!") => field.split_once(' ').map(|(_, path)| path),
            Some("1") => field.splitn(9, ' ').nth(8),
            Some("2") => field.splitn(10, ' ').nth(9),
            Some("u") => field.splitn(11, ' ').nth(10),
            _ => None,
        };
        if let Some(path) = path {
            shown.push(path.to_owned());
        }
    }
    let in_the_way: Vec<String> = shown
        .iter()
        .filter(|path| changes.contains(path))
        .cloned()
        .collect();
    let lock = git
        .read(target, &["rev-parse", "--git-path", "index.lock"])
        .await
        .ok()
        .map(|path| {
            let path = PathBuf::from(path);
            if path.is_absolute() {
                path
            } else {
                target.join(path)
            }
        })
        .is_some_and(|path| path.exists());
    Left {
        shown: shown.len(),
        in_the_way,
        lock,
    }
}

/// What a start says it saw of a folder: ConsensFlow's own reading, never git's words.
pub(super) async fn looked_at(git: Git<'_>, folder: Option<&Path>) -> String {
    let Some(folder) = folder.filter(|folder| folder.is_dir()) else {
        return "no folder".to_owned();
    };
    let changed = git
        .ask(
            folder,
            &["status", "--porcelain=v2", "-z", "--untracked-files=all"],
        )
        .await
        .ok()
        .filter(|said| said.code == 0)
        .map(|said| entries(&said.out).len());
    let operation = under_way(git, folder).await.ok().flatten();
    match (changed, operation) {
        (None, _) => "git could not be read".to_owned(),
        (Some(changed), None) => format!("{changed} files not committed"),
        (Some(changed), Some(what)) => {
            format!("{changed} files not committed and a {what} under way")
        }
    }
}

impl Dispatcher {
    /// `cf task accept` of task `number` by `by` (`checked`: what was checked of a failed
    /// one). A task with work in a copy has it brought into its target first, and is accepted
    /// only once it is there; any other is accepted as before, in one write.
    pub async fn accept_task(
        &self,
        project: i64,
        number: i64,
        by: &str,
        checked: Option<&str>,
    ) -> Result<TaskView, EngineError> {
        let project = self.known_project(project)?;
        // Makings and bring-ins of one project take turns (D1a decision 34).
        let turn = self.copies.turn(project.id);
        let _taken = turn.lock().await;
        let plan = self
            .seams
            .ledger
            .borrow_mut()
            .begin_accept(project.id, number, by, checked)?;
        let bring = match plan {
            AcceptPlan::Plain => {
                let mut ledger = self.seams.ledger.borrow_mut();
                let accepted = match checked {
                    Some(checked) => ledger.accept_failed_task(project.id, number, by, checked)?,
                    None => ledger.accept_task(project.id, number, by)?,
                };
                drop(ledger);
                self.changed();
                return Ok(accepted);
            }
            AcceptPlan::Bring(bring) => bring,
        };
        let main = project_folder(&project);
        let into = match &bring.into {
            Some(feature) => Target {
                folder: feature
                    .folder
                    .as_deref()
                    .map_or_else(PathBuf::new, PathBuf::from),
                copy: Some(feature.id),
                branch: feature.branch.clone(),
                name: format!("T-{}'s branch", feature.task_number),
            },
            None => Target {
                folder: main.clone(),
                copy: None,
                branch: None,
                name: "the project's branch".to_owned(),
            },
        };
        let git = Git::new(&*self.seams.copies);
        let done = if into.copy.is_some() && into.branch.is_none() {
            Err(refused(
                "target-moved",
                format!("{} has no worktree made: nothing was brought in", into.name),
            ))
        } else {
            bring_in(git, &main, &bring, &into).await
        };
        match done {
            Ok(brought) => {
                let accepted = self.seams.ledger.borrow_mut().accept_brought(&Brought {
                    project: project.id,
                    number,
                    by: by.to_owned(),
                    checked: checked.map(str::to_owned),
                    copy: bring.copy.id,
                    result: bring.result,
                    head: brought.head,
                    into: brought.branch,
                })?;
                self.changed();
                Ok(accepted)
            }
            Err(no) => {
                if !no.said.is_empty() {
                    self.seams
                        .log
                        .warn(&format!("T-{number}'s accept: {}: {}", no.kind, no.said));
                }
                self.seams.ledger.borrow_mut().end_accept(bring.copy.id)?;
                self.changed();
                Err(EngineError::Refused(Refusal::with_status(
                    no.kind, no.words, 409,
                )))
            }
        }
    }

    /// At the start: each accept a stop left marked is told once, with what git shows in both
    /// folders, and its mark cleared (D1a decision 30). Nothing is repaired.
    pub async fn tell_stopped_accepts(&self) -> Result<(), EngineError> {
        let stopped = self.seams.ledger.borrow().stopped_ids()?;
        let git = Git::new(&*self.seams.copies);
        let mut first_error = None;
        for id in stopped {
            let result: Result<(), EngineError> = async {
                let copy = self.seams.ledger.borrow().copy(id)?;
                if copy.busy.as_deref() == Some("land")
                    && self.recover_stopped_landing(copy.clone()).await?
                {
                    return Ok(());
                }
                let target = match copy.into_copy_id {
                    Some(into) => self
                        .seams
                        .ledger
                        .borrow()
                        .copy(into)?
                        .folder
                        .map(PathBuf::from),
                    None => self
                        .known_project(copy.project_id)
                        .ok()
                        .map(|project| project_folder(&project)),
                };
                let seen = Seen {
                    copy: looked_at(git, copy.folder.as_deref().map(Path::new)).await,
                    target: looked_at(git, target.as_deref()).await,
                };
                self.seams
                    .ledger
                    .borrow_mut()
                    .tell_stopped(copy.id, &seen)?;
                self.changed();
                Ok(())
            }
            .await;
            if let Err(error) = result {
                self.seams
                    .log
                    .warn(&format!("a stopped copy could not be reconciled: {error}"));
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{entries, is_carried, path_batches, Entry};

    #[test]
    fn a_single_oversized_path_cannot_begin_a_batch() {
        let paths = vec!["small".to_owned(), "x".repeat(10_000)];
        assert!(path_batches(&paths).is_err());
    }

    #[test]
    fn a_status_is_read_entry_by_entry_a_rename_taking_two_fields() {
        let said = "1 .M N... 100644 100644 100644 a a src/a.rs\0\
                    2 R. N... 100644 100644 100644 a a R100 new.rs\0old.rs\0\
                    u UU N... 100644 100644 100644 100644 a b c both.rs\0\
                    ? notes.txt\0\
                    1 A. S... 000000 160000 160000 0 a vendor\0";
        assert_eq!(
            entries(said),
            vec![
                Entry::Tracked {
                    path: "src/a.rs".into(),
                    original: None,
                    staged: '.',
                    changed: 'M',
                    repository: false
                },
                Entry::Tracked {
                    path: "new.rs".into(),
                    original: Some("old.rs".into()),
                    staged: 'R',
                    changed: '.',
                    repository: false
                },
                Entry::Unmerged("both.rs".into()),
                Entry::Untracked("notes.txt".into()),
                Entry::Tracked {
                    path: "vendor".into(),
                    original: None,
                    staged: 'A',
                    changed: '.',
                    repository: true
                },
            ]
        );
    }

    #[test]
    fn a_path_below_a_carried_folder_is_carried() {
        let carried = vec![".claude".to_owned(), "CLAUDE.local.md".to_owned()];
        assert!(is_carried(".claude/settings.json", &carried));
        assert!(is_carried("CLAUDE.local.md", &carried));
        assert!(!is_carried(".claudeX", &carried));
    }
}
