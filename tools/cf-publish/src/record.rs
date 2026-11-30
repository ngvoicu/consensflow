//! What a run read through the API, by what it is: the one record every feed command is held to
//! (the design's "What a proof holds"). Three rules, the same for every command:
//!
//! 1. the first read of a thing notes it;
//! 2. any later read of it that says something else ends the run: the record has *moved*;
//! 3. a command's last act is the last read ([`crate::api::Api::last_read`]): every thing in the
//!    record is read again, by the record's own entries and by no list a command keeps.
//!
//! A record that moved is spent: its [`crate::api::Api`] answers nothing more, reads or writes.
//! What a run writes it puts in the record as it made it: a write opens the entry it changes and
//! closes it with what it must now be.
//!
//! What it holds, by kind: a branch (the commit it is at, or that there is none), a commit and a
//! tree (by id), the rules of a branch, a release looked up by tag (its whole row, or that there is
//! none), and a release's file read by id (the SHA-256 of the bytes). A feed file on the branch is
//! held by its tree: a blob's id is its content's hash, checked where it is read. The listing of
//! releases is never held whole: a release nobody looked up is not in the record.

use std::collections::{BTreeMap, BTreeSet};

use crate::api::{Asset, Release};
use crate::archive::Inspected;
use crate::failure::Failure;

/// A file of a release read by id: where it was, and the SHA-256 of its bytes.
#[derive(Clone, Debug)]
pub(crate) struct Read {
    pub tag: String,
    pub name: String,
    pub sha256: String,
}

/// The reads of one run.
#[derive(Debug, Default)]
pub(crate) struct Record {
    pub branches: BTreeMap<String, Option<String>>,
    pub commits: BTreeMap<String, (String, Vec<String>)>,
    pub trees: BTreeMap<String, BTreeMap<String, String>>,
    pub rules: BTreeMap<String, Vec<String>>,
    pub releases: BTreeMap<String, Option<Release>>,
    pub assets: BTreeMap<u64, Read>,
    /// What the bytes of an archive said, by the ids of the archive and of its signature: read and
    /// verified once a run, and held by the record above afterwards.
    pub inspected: BTreeMap<(u64, u64), Inspected>,
    /// The branches and releases a write of this run has open: reads of them are not held.
    open_branches: BTreeSet<String>,
    open_releases: BTreeSet<String>,
    /// The words of the first read that disagreed: the record is spent.
    moved: Option<String>,
}

/// A release's row as it is held: the files by their id, so that the order of the listing, which a
/// rename changes, is no difference.
pub(crate) fn row(release: Option<&Release>) -> Option<Release> {
    release.map(|release| {
        let mut row = release.clone();
        row.assets.sort_by_key(|asset| asset.id);
        row
    })
}

fn file(asset: &Asset) -> String {
    format!(
        "{} (asset {}, {} bytes, {}, {})",
        asset.name,
        asset.id,
        asset
            .size
            .map_or_else(|| "?".to_string(), |size| size.to_string()),
        asset.state.as_deref().unwrap_or("no state"),
        asset.digest.as_deref().unwrap_or("no digest")
    )
}

/// What differs between two rows of a release, in words.
fn difference(was: Option<&Release>, is: Option<&Release>) -> (String, String) {
    let (Some(was), Some(is)) = (was, is) else {
        let word = |release: Option<&Release>| {
            release.map_or_else(
                || "no such release".to_string(),
                |release| format!("the release {}", release.id),
            )
        };
        return (word(was), word(is));
    };
    let mut first = Vec::new();
    let mut now = Vec::new();
    let mut differs = |what: &str, was: String, is: String| {
        if was != is {
            first.push(format!("{what} {was}"));
            now.push(format!("{what} {is}"));
        }
    };
    differs("id", was.id.to_string(), is.id.to_string());
    differs("draft", was.draft.to_string(), is.draft.to_string());
    differs(
        "prerelease",
        was.prerelease.to_string(),
        is.prerelease.to_string(),
    );
    differs(
        "title",
        format!("{:?}", was.title),
        format!("{:?}", is.title),
    );
    differs("notes", format!("{:?}", was.body), format!("{:?}", is.body));
    let missing = |from: &Release, other: &Release| {
        from.assets
            .iter()
            .filter(|asset| !other.assets.contains(asset))
            .map(file)
            .collect::<Vec<_>>()
    };
    let (gone, came) = (missing(was, is), missing(is, was));
    if !gone.is_empty() || !came.is_empty() {
        let words = |files: Vec<String>| {
            if files.is_empty() {
                "no such file".to_string()
            } else {
                files.join(", ")
            }
        };
        first.push(words(gone));
        now.push(words(came));
    }
    (first.join("; "), now.join("; "))
}

impl Record {
    /// Refuses where the record has moved: nothing more is read or written.
    pub fn alive(&self) -> Result<(), Failure> {
        match &self.moved {
            None => Ok(()),
            Some(first) => Err(Failure::moved(format!(
                "nothing more is read or written by this run, since {first}"
            ))),
        }
    }

    /// The run's record has moved: `what` was read as `first`, and is now `now`.
    pub fn move_off(&mut self, what: &str, first: &str, now: &str) -> Failure {
        let words = format!(
            "the state moved while this ran: {what} is no longer what this run read\n  read first: {first}\n  read now:   {now}\nRun `feeds prove`, then run the operation again."
        );
        self.moved.get_or_insert_with(|| words.clone());
        Failure::moved(words)
    }

    pub fn is_open_branch(&self, branch: &str) -> bool {
        self.open_branches.contains(branch)
    }

    pub fn is_open_release(&self, tag: &str) -> bool {
        self.open_releases.contains(tag)
    }

    pub fn note_release(&mut self, tag: &str, release: Option<&Release>) -> Result<(), Failure> {
        if self.is_open_release(tag) {
            return Ok(());
        }
        let now = row(release);
        match self.releases.get(tag) {
            None => {
                self.releases.insert(tag.to_string(), now);
                Ok(())
            }
            Some(was) if *was == now => Ok(()),
            Some(was) => {
                let (first, now) = difference(was.as_ref(), now.as_ref());
                Err(self.move_off(&format!("the release {tag}"), &first, &now))
            }
        }
    }

    /// The bytes of `asset` read as `sha256`. A file of a release open to a write is not held.
    pub fn note_asset(&mut self, asset: &Asset, sha256: &str) -> Result<(), Failure> {
        if self.is_open_release(&asset.release) {
            return Ok(());
        }
        match self.assets.get(&asset.id) {
            None => {
                self.assets.insert(
                    asset.id,
                    Read {
                        tag: asset.release.clone(),
                        name: asset.name.clone(),
                        sha256: sha256.to_string(),
                    },
                );
                Ok(())
            }
            Some(was) if was.sha256 == sha256 => Ok(()),
            Some(was) => {
                let (what, first) = (
                    format!("{} of {} (asset {})", was.name, was.tag, asset.id),
                    format!("sha256 {}", was.sha256),
                );
                Err(self.move_off(&what, &first, &format!("sha256 {sha256}")))
            }
        }
    }

    pub fn note_commit(
        &mut self,
        sha: &str,
        commit: &(String, Vec<String>),
    ) -> Result<(), Failure> {
        match self.commits.get(sha) {
            None => {
                self.commits.insert(sha.to_string(), commit.clone());
                Ok(())
            }
            Some(was) if was == commit => Ok(()),
            Some(was) => {
                let first = format!("tree {}, parents {:?}", was.0, was.1);
                let now = format!("tree {}, parents {:?}", commit.0, commit.1);
                Err(self.move_off(&format!("the commit {sha}"), &first, &now))
            }
        }
    }

    pub fn note_tree(
        &mut self,
        sha: &str,
        files: &BTreeMap<String, String>,
    ) -> Result<(), Failure> {
        match self.trees.get(sha) {
            None => {
                self.trees.insert(sha.to_string(), files.clone());
                Ok(())
            }
            Some(was) if was == files => Ok(()),
            Some(was) => {
                let (first, now) = (format!("{was:?}"), format!("{files:?}"));
                Err(self.move_off(&format!("the tree {sha}"), &first, &now))
            }
        }
    }

    pub fn note_rules(&mut self, branch: &str, kinds: &[String]) -> Result<(), Failure> {
        match self.rules.get(branch) {
            None => {
                self.rules.insert(branch.to_string(), kinds.to_vec());
                Ok(())
            }
            Some(was) if was == kinds => Ok(()),
            Some(was) => {
                let (first, now) = (was.join(", "), kinds.join(", "));
                Err(self.move_off(&format!("the rules of the branch {branch}"), &first, &now))
            }
        }
    }

    pub fn open_branch(&mut self, branch: &str) {
        self.open_branches.insert(branch.to_string());
    }

    /// The write of `branch` is over: it must now be at `commit`, which the next read is held to.
    pub fn close_branch(&mut self, branch: &str, commit: &str) {
        self.open_branches.remove(branch);
        self.branches
            .insert(branch.to_string(), Some(commit.to_string()));
    }

    pub fn open_release(&mut self, tag: &str) {
        self.open_releases.insert(tag.to_string());
    }

    /// The write of the release `tag` is over: it must now be `release`. Files it no longer holds
    /// are held no more.
    pub fn close_release(&mut self, tag: &str, release: &Release) {
        self.open_releases.remove(tag);
        self.assets.retain(|id, read| {
            read.tag != tag || release.assets.iter().any(|asset| asset.id == *id)
        });
        self.releases.insert(tag.to_string(), row(Some(release)));
    }
}
