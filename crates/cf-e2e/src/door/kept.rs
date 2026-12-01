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

/// The most entries of a kept home's data that are looked at: a home of test files holds far
/// fewer, and one that holds more is none.
const MOST_ENTRIES: usize = 100_000;

/// Why agy's data below `folder` (`.gemini`) leads into a store of the account's, where it does
/// (T-2489 1): a kept home whose `.gemini`, `antigravity-cli`, login file or any other entry is
/// a link into the account's own would run agy on the account's login and write in its store.
/// Every link below `.gemini` is judged by where it leads: into a store, or to a folder that
/// holds one. `.gemini` and `antigravity-cli` are read through a link as well; no other linked
/// folder is read (what it holds is not the home's). A folder that cannot be listed leaves this
/// unsaid, and refuses.
fn leads_into_a_store(folder: &Path) -> Result<(), String> {
    let said = |at: &Path, why: &str| format!("{} {why}", at.display());
    let protected = account::protected();
    let data = folder.join(".gemini");
    let app = data.join("antigravity-cli");
    let mut next = vec![data.clone()];
    let mut looked = 0_usize;
    while let Some(at) = next.pop() {
        looked += 1;
        if looked > MOST_ENTRIES {
            return Err(said(&at, "is one entry too many for a home of test files"));
        }
        let found = match std::fs::symlink_metadata(&at) {
            Ok(found) => found,
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => continue,
            Err(why) => return Err(said(&at, &format!("cannot be looked at: {why}"))),
        };
        let link = found.file_type().is_symlink();
        if link {
            if super::inside_protected(&at) {
                return Err(said(
                    &at,
                    "leads into a store of a harness or of the account",
                ));
            }
            match place::real(&at) {
                Ok(real) if real.is_dir() => {
                    place::tree_holds_no_root(&real, &protected).map_err(|why| {
                        said(&at, &format!("leads to a folder that holds a store: {why}"))
                    })?;
                }
                Ok(_) => {}
                // A link that leads nowhere, in no store: nothing is below it.
                Err(why) if why.kind() == std::io::ErrorKind::NotFound => continue,
                Err(why) => return Err(said(&at, &format!("cannot be followed: {why}"))),
            }
        }
        let read_through = at == data || at == app;
        if !(found.is_dir() || (link && read_through && at.is_dir())) {
            continue;
        }
        let unlisted = |why: std::io::Error| said(&at, &format!("cannot be listed: {why}"));
        for entry in std::fs::read_dir(&at).map_err(unlisted)? {
            next.push(entry.map_err(unlisted)?.path());
        }
    }
    Ok(())
}

/// Registers `folder` as a kept home of this run: a folder that is there, in no store of the
/// account's, holding none, and whose agy data leads into none. Why not, where it is not one.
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
    leads_into_a_store(folder).map_err(|why| refused(&why))?;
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

    /// Makes the folders from `top` down to `folder`, in a folder no door made.
    #[cfg(unix)]
    fn foreign_dirs(top: &Path, folder: &Path) {
        let below: Vec<_> = folder.ancestors().take_while(|each| *each != top).collect();
        for each in below.into_iter().rev() {
            crate::standin_process::foreign_dir(each);
        }
    }

    /// T-2489 1: a folder that is itself no store, and holds none, but leads into one from below
    /// (`.gemini`, `.gemini/antigravity-cli`, the login file, any folder agy writes) is no kept
    /// home: agy run with it as `HOME` would use the account's own login and write in its store.
    #[cfg(unix)]
    #[test]
    fn a_folder_that_leads_into_a_store_from_below_is_no_kept_home() {
        use std::os::unix::fs::symlink;
        let around = crate::door::made("cf-kept-owner-").unwrap();
        let store = around.path().join("owner/.gemini");
        crate::door::make_dir(store.join("antigravity-cli/brain")).unwrap();
        crate::door::write(
            store.join("antigravity-cli/antigravity-oauth-token"),
            "owner",
        )
        .unwrap();
        let _root = crate::door::account::TestRoot::add(&store);
        for (link, to) in [
            (".gemini", ""),
            (".gemini/antigravity-cli", "antigravity-cli"),
            (
                ".gemini/antigravity-cli/antigravity-oauth-token",
                "antigravity-cli/antigravity-oauth-token",
            ),
            (".gemini/antigravity-cli/brain", "antigravity-cli/brain"),
            (".gemini/config", "config-not-there-yet"),
        ] {
            // A folder no door made, as a kept home is.
            let kept = crate::standin_process::unowned_tempdir();
            let at = kept.path().join(link);
            foreign_dirs(kept.path(), at.parent().unwrap());
            let to = if to.is_empty() {
                store.clone()
            } else {
                store.join(to)
            };
            symlink(&to, &at).unwrap();
            let refused = register(kept.path());
            assert!(
                refused.is_err(),
                "{link} leads into a store, and the folder was registered"
            );
            assert!(refused.unwrap_err().to_string().contains("is no kept home"));
            assert!(!is_kept(kept.path()), "{link}");
        }
        // `.gemini` linked to a folder of test files whose `antigravity-cli` leads into it.
        let elsewhere = crate::standin_process::unowned_tempdir();
        symlink(
            store.join("antigravity-cli"),
            elsewhere.path().join("antigravity-cli"),
        )
        .unwrap();
        let kept = crate::standin_process::unowned_tempdir();
        symlink(elsewhere.path(), kept.path().join(".gemini")).unwrap();
        assert!(
            register(kept.path()).is_err(),
            "a linked .gemini was not read"
        );
        // A kept home with plain folders, and a link that stays in it, is one.
        let kept = crate::standin_process::unowned_tempdir();
        let app = kept.path().join(".gemini/antigravity-cli");
        foreign_dirs(kept.path(), &app.join("brain"));
        symlink(app.join("brain"), app.join("latest")).unwrap();
        register(kept.path()).unwrap();
    }

    /// T-2489 5: the lock's open follows no link, whatever stands at its name by the time it
    /// opens: a link put there after the look at it would have been followed into the file it
    /// names.
    #[cfg(unix)]
    #[test]
    fn the_locks_open_follows_no_link() {
        let folder = crate::door::made("cf-kept-lock-").unwrap();
        let theirs = folder.path().join("theirs");
        crate::door::write(&theirs, "theirs").unwrap();
        for target in [theirs, folder.path().join("not-there")] {
            let lock = folder.path().join("lock");
            crate::door::symlink(&target, &lock).unwrap();
            let opened = super::super::open_lock(&lock);
            assert!(
                opened.is_err(),
                "the link to {} was followed",
                target.display()
            );
            crate::door::remove(&lock).unwrap();
        }
        super::super::open_lock(&folder.path().join("lock")).unwrap();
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
        assert!(crate::door::sealed(vars("HOME"), &[], cfg!(windows)).is_err());
        register(kept.path()).unwrap();
        crate::door::sealed(vars("HOME"), &[], cfg!(windows)).unwrap();
        let refused = crate::door::sealed(vars("CODEX_HOME"), &[], cfg!(windows)).unwrap_err();
        assert!(refused.contains("CODEX_HOME"), "{refused}");
    }

    /// On Windows agy finds its home by `USERPROFILE` (seen on zeewin2, T-2523: a start with
    /// `USERPROFILE` named made its `.gemini` there, whatever `HOME` said), so the seal takes
    /// `USERPROFILE` naming a kept home as well, and still no other variable.
    #[cfg(windows)]
    #[test]
    fn the_seal_takes_the_profile_of_a_kept_home_on_windows() {
        use std::ffi::OsString;
        let kept = crate::standin_process::unowned_tempdir();
        let run = crate::door::made("cf-kept-run-").unwrap();
        let vars = |home_of: &[&str]| -> Vec<(OsString, OsString)> {
            super::super::spawn::HOME_VARS
                .iter()
                .map(|name| {
                    let at = if home_of.contains(name) {
                        kept.path()
                    } else {
                        run.path()
                    };
                    ((*name).into(), at.into())
                })
                .collect()
        };
        register(kept.path()).unwrap();
        crate::door::sealed(vars(&["HOME", "USERPROFILE"]), &[], true).unwrap();
        // With the profile's two halves given, joined as the kept home is (T-2524).
        let mut halves = vars(&["HOME", "USERPROFILE"]);
        if let Some((drive, path)) = crate::standin_process::drive_and_path(kept.path()) {
            halves.push(("HOMEDRIVE".into(), drive.into()));
            halves.push(("HOMEPATH".into(), path.into()));
        }
        crate::door::sealed(halves, &[], true).unwrap();
        let refused = crate::door::sealed(vars(&["APPDATA"]), &[], true).unwrap_err();
        assert!(refused.contains("APPDATA"), "{refused}");
        let refused = crate::door::sealed(vars(&["LOCALAPPDATA"]), &[], true).unwrap_err();
        assert!(refused.contains("LOCALAPPDATA"), "{refused}");
    }
}
