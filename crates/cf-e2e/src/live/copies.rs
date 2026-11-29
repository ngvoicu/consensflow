//! The login copies the kit made, each by the path it made it at (T-2473): a teardown removes
//! each by that path before it walks any folder, whether or not the folder can be listed, and
//! one that cannot be removed fails the run, naming where it still is.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use crate::door::Removed;

/// The copies there are, by the path each was made at.
static MADE: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

fn registered() -> std::sync::MutexGuard<'static, BTreeSet<PathBuf>> {
    MADE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Notes the login copy the kit made at `path`.
pub fn made(path: &Path) {
    registered().insert(path.to_path_buf());
}

/// The copies made below `folder`, or `folder` itself.
pub fn below(folder: &Path) -> Vec<PathBuf> {
    registered()
        .iter()
        .filter(|path| path.starts_with(folder))
        .cloned()
        .collect()
}

/// Removes the copy at `path` by that path, and says where it still is where it could not.
pub fn remove(path: &Path) -> Option<String> {
    let why = match crate::door::Door::of_run().remove_in_made(path) {
        Removed::Left(_, why) => Some(why),
        // A say-only run keeps its copies, and says so itself.
        Removed::Said(_) => None,
        // The door reads a path whose folder it cannot resolve as not there: the entry decides.
        Removed::Removed(_) | Removed::Absent(_) => {
            match crate::door::reads::symlink_metadata(path) {
                Err(failed) if failed.kind() == io::ErrorKind::NotFound => None,
                Ok(_) => Some("it is still there".to_owned()),
                Err(failed) => Some(failed.to_string()),
            }
        }
    };
    if why.is_none() {
        registered().remove(path);
    }
    why.map(|why| {
        format!(
            "the login copy at {} could not be removed and still holds a login: remove it by hand ({why})",
            path.display()
        )
    })
}

/// Removes every copy of `paths`, each by its path: the lines of those that stay.
pub fn remove_all(paths: &[PathBuf]) -> Vec<String> {
    paths.iter().filter_map(|path| remove(path)).collect()
}

/// [`remove_all`] for a destructor, which can return nothing: each line is said, and the run
/// fails of them (a panic) unless one is already unwinding.
pub fn end(paths: &[PathBuf]) {
    let left = remove_all(paths);
    if left.is_empty() {
        return;
    }
    for line in &left {
        super::said(line);
    }
    if !std::thread::panicking() {
        panic!("{}", left.join("\n"));
    }
}
