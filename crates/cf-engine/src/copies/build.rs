//! A cancelled task's build folders, freed (leads step 24a; D1a decisions 43 and 44). The
//! person names the folders of a copy that are a build's; a cancel marks its copy, and a
//! feature's own copy at a feature's cancel. Each pass begins the freeing of a marked copy
//! apart and waits for none of it. A freeing takes the project's turn, waits while a window of
//! the copy is open, and deletes a folder only where it is a real folder of the copy, git
//! ignores it and tracks no file under it. Whatever came of it, it is tried once: the mark is
//! cleared, and a folder left is told to the person once.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use cf_ledger::{CopyRow, Freed};

use super::carry::apart;
use super::kept::{real_folders, Way};
use crate::dispatcher::Dispatcher;
use crate::git::Git;
use crate::runtime::begin;
use crate::seams::EngineError;

/// Why a build folder was left, as the person's note says it.
pub(super) const LINK: &str = "is or holds a link";
pub(super) const NOT_A_FOLDER: &str = "is not a folder";
pub(super) const NOT_IGNORED: &str = "git does not ignore it";
pub(super) const TRACKED: &str = "git tracks files in it";
pub(super) const UNREAD: &str = "git could not be read";
pub(super) const NOT_DELETED: &str = "could not be deleted whole";

/// What the checks of one folder came to.
#[derive(Debug, PartialEq, Eq)]
enum Checked {
    /// Not there at any part: nothing to free, and nothing said.
    Nothing,
    Left(&'static str),
    Free,
}

fn way_why(way: Way) -> Checked {
    match way {
        Way::Missing => Checked::Nothing,
        Way::Link => Checked::Left(LINK),
        Way::NotAFolder => Checked::Left(NOT_A_FOLDER),
    }
}

impl Dispatcher {
    /// Begins, apart, the freeing of each copy whose build folders wait and is not being freed
    /// already: the pass waits for none of it.
    pub(crate) async fn free_builds_due(self: &Rc<Self>) -> Result<(), EngineError> {
        let due = self.seams.ledger.borrow().builds_to_free()?;
        for row in due {
            if !self.copies.freeing.borrow_mut().insert(row.id) {
                continue;
            }
            let this = Rc::clone(self);
            let id = row.id;
            drop(
                begin(&*self.seams.spawn, async move {
                    if let Err(failed) = this.free_build(row).await {
                        this.seams.log.warn(&format!(
                            "a copy's build folders could not be freed: {failed}"
                        ));
                    }
                    this.copies.freeing.borrow_mut().remove(&id);
                })
                .await,
            );
        }
        Ok(())
    }

    /// Frees the build folders of the marked copy `row`, once.
    async fn free_build(&self, row: CopyRow) -> Result<(), EngineError> {
        let turn = self.copies.turn(row.project_id);
        let _taken = turn.lock().await;
        let row = self.seams.ledger.borrow().copy(row.id)?;
        if row.removed_at.is_some() {
            return self.freed(row.id, &Freed::default());
        }
        // A copy marked, or a window of it open or opening: the mark stays for a later pass.
        if row.busy.is_some() || !self.open_windows_of(row.id)?.is_empty() {
            return Ok(());
        }
        let folders = self
            .known_project(row.project_id)?
            .copies
            .map(|copies| copies.build_folders)
            .unwrap_or_default();
        let Some(copy) = row.folder.as_deref().map(PathBuf::from) else {
            return self.freed(row.id, &Freed::default());
        };
        let git = Git::new(&*self.seams.copies);
        let mut freed = Freed::default();
        for folder in folders {
            match self.check_build(git, &copy, &folder).await {
                Checked::Nothing => {}
                Checked::Left(why) => freed.left.push((folder, why)),
                Checked::Free => {
                    let (at, path) = (copy.clone(), folder.clone());
                    let deleted = apart(&*self.seams.copies, move || Ok(delete(&at, &path)))
                        .await
                        .unwrap_or(Checked::Left(NOT_DELETED));
                    match deleted {
                        Checked::Free => freed.freed.push(folder),
                        Checked::Nothing => {}
                        Checked::Left(why) => freed.left.push((folder, why)),
                    }
                }
            }
        }
        self.freed(row.id, &freed)
    }

    fn freed(&self, copy: i64, freed: &Freed) -> Result<(), EngineError> {
        self.seams.ledger.borrow_mut().build_freed(copy, freed)?;
        self.changed();
        Ok(())
    }

    /// Checks a to c of one build folder of `copy`, before its delete.
    async fn check_build(&self, git: Git<'_>, copy: &Path, folder: &str) -> Checked {
        // a: a real folder, from the copy's root down.
        if let Err(way) = real_folders(copy, Path::new(folder), true) {
            return way_why(way);
        }
        // b: git's rules ignore it, whatever the index holds (c asks the index).
        match git
            .ask(copy, &["check-ignore", "-q", "--no-index", "--", folder])
            .await
        {
            Ok(said) if said.code == 0 => {}
            Ok(said) if said.code == 1 => return Checked::Left(NOT_IGNORED),
            _ => return Checked::Left(UNREAD),
        }
        // c: no tracked file under it.
        match git
            .ask(
                copy,
                &["--literal-pathspecs", "ls-files", "-z", "--", folder],
            )
            .await
        {
            Ok(said) if said.code == 0 && said.out.is_empty() => Checked::Free,
            Ok(said) if said.code == 0 => Checked::Left(TRACKED),
            _ => Checked::Left(UNREAD),
        }
    }
}

/// Check a again, and the delete, with nothing between: `remove_dir_all` follows no link below
/// the folder and removes one it meets as the link.
fn delete(copy: &Path, folder: &str) -> Checked {
    if let Err(way) = real_folders(copy, Path::new(folder), true) {
        return way_why(way);
    }
    match std::fs::remove_dir_all(copy.join(folder)) {
        Ok(()) => Checked::Free,
        Err(_) => Checked::Left(NOT_DELETED),
    }
}
