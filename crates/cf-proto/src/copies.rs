//! A project's kept copies, as the page reads them in Project settings (leads step 24a,
//! `[LEAD-38]`; copy-per-task's CPT-08 and CPT-11): the list (`copies.list`), what git says of
//! one (`copy.look`) and its removal (`copy.remove`). A field marked optional is left out where
//! it has nothing to say, never `null`, and a `true`-only flag is never `false`; a list that is
//! not optional is always there.

use serde::{Deserialize, Serialize};

/// A copy with a folder named: the facts the ledger holds of it (the contract's section 2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeptCopy {
    pub id: i64,
    /// The number of the task it was made for.
    pub task: i64,
    /// That task's title and state; left out where its row is gone or deleted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// It is a feature's own copy.
    #[serde(default, skip_serializing_if = "is_false")]
    pub feature: bool,
    /// The feature, by its task's number, whose branch its accept brings it into.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub into: Option<i64>,
    /// A feature's own copy: the commit its last landing took.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub landed: Option<String>,
    pub folder: String,
    pub branch: String,
    pub base: String,
    /// Left out: named, never made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made_at: Option<String>,
    /// Only in `copy.look`'s and `copy.remove`'s answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed_at: Option<String>,
    /// `accept`, `land` or `remove`: what is being done to it now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub busy: Option<String>,
    /// Tasks queued, working, waiting or paused in a window of it.
    pub at_work: Vec<i64>,
    /// Paths the making that stands carried in.
    pub carried: usize,
    /// Its build folders wait to be freed.
    #[serde(default, skip_serializing_if = "is_false")]
    pub free_build: bool,
}

/// A page of `copies.list`: oldest first, 200 a page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeptCopies {
    pub copies: Vec<KeptCopy>,
    /// The last id of a page that is not the last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<i64>,
    /// How many there are, every page.
    pub total: i64,
}

/// Paths: how many, and the first of them in git's order, 100 at most and 64 KiB of path bytes
/// at most.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Paths {
    pub count: usize,
    pub first: Vec<String>,
}

/// The most paths a [`Paths`] names.
pub const PATHS_NAMED: usize = 100;

/// The most bytes of path a [`Paths`] names.
pub const PATHS_BYTES: usize = 64 * 1024;

impl Paths {
    /// `all`, counted, the first of them named within the bounds.
    pub fn of(all: &[String]) -> Self {
        let mut first = Vec::new();
        let mut bytes = 0;
        for path in all.iter().take(PATHS_NAMED) {
            bytes += path.len();
            if bytes > PATHS_BYTES {
                break;
            }
            first.push(path.clone());
        }
        Self {
            count: all.len(),
            first,
        }
    }
}

/// The branch a copy's commits are counted against: the feature's, with its task's number, or
/// the one checked out in the project's folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LookTarget {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<i64>,
}

/// One refusal Remove would give now: its code and its words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Because {
    pub kind: String,
    pub words: String,
}

/// What git says of one copy now (`copy.look`), and whether Remove would take it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyLook {
    pub copy: KeptCopy,
    /// Its folder is a directory.
    pub there: bool,
    /// Git lists it as a worktree of the project's repository, not prunable, its top the folder.
    pub registered: bool,
    /// Neither there nor registered: Remove only marks the row.
    #[serde(default, skip_serializing_if = "is_false")]
    pub gone: bool,
    /// Its own branch is checked out in it.
    pub on_branch: bool,
    /// `git worktree lock`.
    pub locked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mid_operation: Option<String>,
    /// Handles with a window open or opening in it.
    pub windows: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<LookTarget>,
    /// Commits of its branch not in the target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_in: Option<u64>,
    /// Tracked changes, unmerged paths, new files that were not carried in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uncommitted: Option<Paths>,
    /// Carried files whose bytes are no longer what was carried.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried_changed: Option<Paths>,
    /// Unchanged carried files Remove deletes itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried_goes: Option<usize>,
    /// Ignored files, and ignored folders as one line each (a trailing `/`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ignored: Option<Paths>,
    /// Tracked files hidden by assume-unchanged or skip-worktree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flagged: Option<Paths>,
    pub removable: bool,
    /// Every refusal Remove would give now, in Remove's order.
    pub because: Vec<Because>,
}

/// What a removal git ended midway left in the folder (Windows): the paths, relative to it, in
/// `/`, sorted, and the processes that hold the first of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Left {
    pub count: usize,
    /// The walk stopped at 10,000 entries.
    #[serde(default, skip_serializing_if = "is_false")]
    pub more: bool,
    pub first: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holders: Option<Vec<u32>>,
}

/// `copy.remove`'s answer: the copy, its `removedAt` set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyRemoved {
    pub copy: KeptCopy,
    /// The folder was not there and git did not list it: only the row was marked.
    #[serde(default, skip_serializing_if = "is_false")]
    pub gone: bool,
    /// Git no longer lists the folder, and it still holds something.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<Left>,
}

/// How long the app waits for `copy.remove`: git's ten minutes for a change and a minute of
/// reads.
pub const COPY_REMOVE_DEADLINE_MS: u64 = 660_000;

/// How long the app waits for a read of git in one copy (`copy.look`).
pub const COPY_READ_DEADLINE_MS: u64 = 120_000;

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_false(value: &bool) -> bool {
    !*value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_copy_leaves_out_what_it_has_nothing_to_say_of_and_never_says_false() {
        let copy = KeptCopy {
            id: 3,
            task: 12,
            title: None,
            state: None,
            feature: false,
            into: None,
            landed: None,
            folder: "/c/T-12".into(),
            branch: "cf/T-12".into(),
            base: "abc".into(),
            made_at: None,
            removed_at: None,
            busy: None,
            at_work: Vec::new(),
            carried: 0,
            free_build: false,
        };
        assert_eq!(
            serde_json::to_value(&copy).unwrap(),
            serde_json::json!({
                "id": 3, "task": 12, "folder": "/c/T-12", "branch": "cf/T-12", "base": "abc",
                "atWork": [], "carried": 0
            })
        );
    }

    #[test]
    fn paths_name_a_hundred_at_most_and_sixty_four_kib_at_most() {
        let many: Vec<String> = (0..150).map(|n| format!("p{n}")).collect();
        let paths = Paths::of(&many);
        assert_eq!((paths.count, paths.first.len()), (150, 100));
        let long: Vec<String> = (0..10).map(|_| "x".repeat(20_000)).collect();
        let paths = Paths::of(&long);
        assert_eq!((paths.count, paths.first.len()), (10, 3));
    }
}
