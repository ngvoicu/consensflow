//! The kept homes of a run: the third ground the seal and the write door know, beside a folder the
//! run made and one it was told to read (K3, `live-kit-isolation-doors.md`: agy's).
//!
//! agy's login is a file in the home it runs on, and the kit copies, reads and prints no login: it
//! runs agy **in a kept home of test files** ([`crate::live::agy_home`]), `HOME` pointed at it.
//! A kept home is registered by the one install that runs in it, and then, and only for it:
//!
//! - the seal takes `HOME` naming it, as spelled by the run (no other home variable, and no folder
//!   below it); a harness's store is still refused, so a kept home that is one is none;
//! - the write door takes the kit's one lock file in it and the conversation entries the run made
//!   ([`super::Door::agy_run_lock`], [`super::Door::remove_conversation`]); nothing else is
//!   written or removed there.
//!
//! The folders registered are told to the programs the door starts ([`VARIABLE`]), so that a
//! stand-in window of the same run holds the seal on the same ground.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use super::{account, place};

/// The kit's variable that names the kept homes to a program the door starts: the paths, as the
/// platform's list of paths. Only the door sets it.
pub const VARIABLE: &str = "CF_LIVE_KEPT_HOMES";

static KEPT: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Registers `folder` as a kept home of this run: a folder that is there, in no store of the
/// account's and holding none. Why not, where it is not one.
pub fn register(folder: &Path) -> crate::Result {
    let refused =
        |why: &str| crate::Error::LiveApp(format!("{} is no kept home: {why}", folder.display()));
    if !folder.is_absolute() {
        return Err(refused("it is no absolute path"));
    }
    let real = place::real(folder).map_err(|why| refused(&why.to_string()))?;
    if !real.is_dir() {
        return Err(refused("it is no folder"));
    }
    if super::inside_protected(folder) {
        return Err(refused(
            "it is inside a store of a harness or of the account",
        ));
    }
    place::tree_holds_no_root(&real, &account::protected())
        .map_err(|why| refused(&why.to_string()))?;
    let mut held = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if !held.iter().any(|kept| kept == folder) {
        held.push(folder.to_path_buf());
    }
    Ok(())
}

/// The kept homes this process knows: the ones it registered, and the ones the door that started
/// it told it.
fn known() -> Vec<PathBuf> {
    let mut known = KEPT.lock().unwrap_or_else(PoisonError::into_inner).clone();
    if let Some(told) = account::lookup_in_this_process(VARIABLE) {
        known.extend(std::env::split_paths(&told));
    }
    known
}

/// Whether `path` is a kept home of this run, as it was registered or by where both resolve.
pub fn is_kept(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    known().iter().any(|kept| {
        kept == path
            || matches!((place::real(kept), place::real(path)), (Ok(kept), Ok(path)) if kept == path)
    })
}

/// What a program the door starts is told of the kept homes: nothing where the run has none.
pub(super) fn child_vars() -> Vec<(String, String)> {
    let known = known();
    if known.is_empty() {
        return Vec::new();
    }
    std::env::join_paths(&known)
        .ok()
        .and_then(|joined| joined.into_string().ok())
        .map(|joined| vec![(VARIABLE.to_owned(), joined)])
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A registered folder is the run's kept home, by its spelling and by where it resolves; a
    /// folder that was never registered, one below it, and one that is not there are none.
    #[test]
    fn only_a_registered_folder_is_a_kept_home() {
        let kept = crate::door::made("cf-kept-").unwrap();
        let other = crate::door::made("cf-kept-other-").unwrap();
        assert!(!is_kept(kept.path()));
        register(kept.path()).unwrap();
        assert!(is_kept(kept.path()));
        assert!(!is_kept(other.path()));
        assert!(!is_kept(&kept.path().join("below")));
        assert!(register(&other.path().join("not-there")).is_err());
        assert!(register(Path::new("relative")).is_err());
    }

    /// A folder inside a protected root, and one that holds a root, is no kept home.
    #[test]
    fn a_folder_in_a_store_or_holding_one_is_no_kept_home() {
        let around = crate::door::made("cf-kept-store-").unwrap();
        let store = around.path().join("store");
        let inside = store.join("inside");
        crate::door::make_dir(&inside).unwrap();
        let _root = crate::door::account::TestRoot::add(&store);
        for refused in [store.as_path(), inside.as_path(), around.path()] {
            let said = register(refused).unwrap_err().to_string();
            assert!(said.contains("is no kept home"), "{said}");
            assert!(!is_kept(refused));
        }
    }

    /// The seal takes `HOME` naming a kept home, and no other home variable naming it.
    #[test]
    fn the_seal_takes_home_alone_on_a_kept_home() {
        use std::ffi::OsString;
        // A folder no door made, as a kept home is.
        let kept = crate::standin_process::unowned_tempdir();
        let run = crate::door::made("cf-kept-run-").unwrap();
        let vars = |home_of: &str| -> Vec<(OsString, OsString)> {
            let mut env: Vec<(OsString, OsString)> = super::super::spawn::HOME_VARS
                .iter()
                .map(|name| ((*name).into(), run.path().into()))
                .collect();
            env.retain(|(name, _)| name != home_of);
            env.push((home_of.into(), kept.path().into()));
            env
        };
        assert!(crate::door::sealed(vars("HOME"), &[], false).is_err());
        register(kept.path()).unwrap();
        crate::door::sealed(vars("HOME"), &[], false).unwrap();
        let refused = crate::door::sealed(vars("CODEX_HOME"), &[], false).unwrap_err();
        assert!(refused.contains("CODEX_HOME"), "{refused}");
    }
}
