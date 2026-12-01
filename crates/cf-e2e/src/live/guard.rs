//! What a live test that copies a harness's config folder guards itself with (T-816): that
//! the login in it is kept where a copy cannot carry it, and that the copy is removed when
//! the run ends or fails. Here, and not in the live test's own file, where the kit holds every
//! test to be ignored unless asked for.

use std::io;
use std::path::Path;

use serde_json::Value;

use crate::door::source::Source as Owned;

/// Devin's store as named by the rig, refused unless its real path is run-owned.
pub fn devin_store_path(
    windows: bool,
    env: &[(String, String)],
) -> crate::Result<std::path::PathBuf> {
    let name = if windows { "APPDATA" } else { "XDG_DATA_HOME" };
    let data = env
        .iter()
        .rev()
        .find(|(key, _)| {
            if windows {
                key.eq_ignore_ascii_case(name)
            } else {
                key == name
            }
        })
        .map(|(_, value)| value.as_str())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| crate::Error::Daemon(format!("the rig gives Devin no {name}")))?;
    let path = crate::devin_store::location(
        windows,
        "",
        windows.then_some(data),
        (!windows).then_some(data),
    );
    if !crate::door::is_made_or_below(Path::new(data)) || !run_owned_devin_store(&path) {
        return Err(crate::Error::Daemon(
            "Devin's store is outside the run's own roots".to_owned(),
        ));
    }
    Ok(path)
}

/// SQLite may open a journal, WAL and shared-memory file beside the database as well.
pub fn run_owned_devin_store(path: &Path) -> bool {
    ["", "-journal", "-wal", "-shm"].into_iter().all(|suffix| {
        let mut name = path.as_os_str().to_os_string();
        name.push(suffix);
        crate::door::is_made_or_below(Path::new(&name))
    })
}

/// Whether every login Muse's `auth.json` names is kept in the keychain (`providers.<name>.storage`
/// is `keychain`). Only that key is read, and never printed. A login held in a file is a
/// secret the copy of the config would carry, and Muse refreshes an expiring token it finds,
/// which rotates the one the human's own login depends on: nothing is copied then.
pub fn login_in_keychain(auth: &str) -> std::result::Result<(), String> {
    let refused = |why: &str| {
        Err(format!(
            "{why}: the config of Muse is not copied, for a copy of a login that is held anywhere but the keychain could be refreshed and rotate the token the human's own login depends on"
        ))
    };
    let Ok(found) = serde_json::from_str::<Value>(auth) else {
        return refused("Muse's auth.json is not JSON");
    };
    let providers = found
        .get("providers")
        .and_then(Value::as_object)
        .filter(|providers| !providers.is_empty());
    let Some(providers) = providers else {
        return refused("Muse's auth.json names no login");
    };
    if providers
        .values()
        .all(|login| login.get("storage").and_then(Value::as_str) == Some("keychain"))
    {
        Ok(())
    } else {
        refused("a login of Muse's is not kept in the keychain")
    }
}

/// The scratch folder of a run, a folder the door made ([`crate::door::made`]) and removed through
/// it when it is dropped: whether the run ended or failed on an assertion, a copy of the human's
/// Muse config is never left in the temporary folder.
pub struct Scratch(crate::door::Made);

impl Scratch {
    /// A folder of its own in the machine's temp folder, its name begun with `prefix`.
    pub fn made(prefix: &str) -> io::Result<Self> {
        crate::door::made(prefix).map(Self)
    }

    /// Where it is.
    pub fn path(&self) -> &Path {
        self.0.path()
    }
}

/// What a run copies of a harness's folders: a file as it is, with the mode it had (a login
/// file is 0600, and `files::copy` writes fresh bytes at the process's default, 0644: T-841),
/// in folders only the owner enters.
pub fn copy_kept(from: impl Into<Owned>, to: &Path) -> io::Result<()> {
    let from = from.into();
    if let Some(folder) = to.parent() {
        crate::door::make_dir_private(folder)?;
    }
    // `fs::copy` opens the target with the source's mode and copies its permission bits.
    Ok(from.copy_keeping_mode_into(to)?)
}

/// The folder `from` copied to `to` the same way, the files under it too.
pub fn copy_folder_kept(from: impl Into<Owned>, to: &Path) -> io::Result<()> {
    let from = from.into();
    from.copy_tree_into(to, &|_| false)
        .map_err(|error| io::Error::other(error.to_string()))
}

/// Copy a Muse login only after removing refresh-named keys, in a private file.
pub fn copy_muse_login(from: impl Into<Owned>, to: &Path) -> io::Result<()> {
    let from = from.into();
    let text = from.read_to_string()?;
    copy_muse_login_text(&text, to)
}

/// Copy the same in-memory login that was checked by the caller.
fn copy_muse_login_text(text: &str, to: &Path) -> io::Result<()> {
    use std::io::Write as _;
    let copy =
        crate::muse::login_copy(text).map_err(|error| io::Error::other(error.to_string()))?;
    if let Some(folder) = to.parent() {
        crate::door::make_dir_private(folder)
            .map_err(|error| io::Error::other(error.to_string()))?;
    }
    crate::door::create_new_private(to)
        .map_err(|error| io::Error::other(error.to_string()))?
        .write_all(copy.as_bytes())?;
    super::copies::made(to);
    Ok(())
}

/// What a run of Muse's reads copies of the human's folders into `scratch`: the login file
/// (its secret is in the keychain, which the copy does not carry) and the model catalog cache,
/// and nothing else of the config (the settings and their backup, what it trusts) or of the data
/// (its sessions): Muse lists the account's models from the cache and the login alone.
pub fn copy_muse_into(home: impl Into<Owned>, scratch: &Path, auth: &str) -> io::Result<()> {
    let home = home.into();
    copy_muse_login_text(auth, &scratch.join("config/muse/auth.json"))?;
    copy_folder_kept(
        home.join(".local/share/muse/model-catalog"),
        &scratch.join("data/muse/model-catalog"),
    )
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    #[test]
    fn kit_round3_muse_catalog_skips_links_out() {
        let root = crate::door::made("cf-muse-catalog-").unwrap();
        let foreign = crate::door::made("t-").unwrap();
        crate::door::write(foreign.path().join("login"), "fabricated refresh token").unwrap();
        let catalog = root.path().join("catalog");
        crate::door::make_dir(&catalog).unwrap();
        crate::door::symlink(foreign.path().join("login"), catalog.join("leak")).unwrap();
        let target = root.path().join("copy");
        super::copy_folder_kept(&catalog, &target).unwrap();
        assert!(
            !target.join("leak").exists(),
            "a linked-out login was copied"
        );
    }

    use super::*;

    #[test]
    fn kit_disclosure_devin_store_refuses_foreign_home_fallback() {
        let owner = crate::standin_process::unowned_tempdir();
        let env = vec![("HOME".to_owned(), owner.path().display().to_string())];
        assert!(
            devin_store_path(false, &env).is_err(),
            "a foreign HOME was returned"
        );
        assert!(devin_store_path(true, &env).is_err());
        let run = crate::door::made("cf-devin-store-").unwrap();
        for (windows, key) in [(false, "XDG_DATA_HOME"), (true, "APPDATA")] {
            let env = vec![(key.to_owned(), run.path().display().to_string())];
            assert!(devin_store_path(windows, &env)
                .unwrap()
                .starts_with(run.path()));
            let foreign = vec![(key.to_owned(), owner.path().display().to_string())];
            assert!(devin_store_path(windows, &foreign).is_err());
        }
        #[cfg(unix)]
        {
            let store = run.path().join("devin/cli/sessions.db");
            crate::door::make_dir(store.parent().unwrap()).unwrap();
            let foreign = owner.path().join("sessions.db");
            crate::standin_process::foreign_write(&foreign, "fabricated");
            crate::door::symlink(&foreign, &store).unwrap();
            for (windows, key) in [(false, "XDG_DATA_HOME"), (true, "APPDATA")] {
                let env = vec![(key.to_owned(), run.path().display().to_string())];
                assert!(devin_store_path(windows, &env).is_err());
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn kit_disclosure_devin_store_refuses_foreign_sqlite_sidecars() {
        let run = crate::door::made("cf-devin-sidecar-").unwrap();
        let foreign = crate::standin_process::unowned_tempdir();
        let store = run.path().join("devin/cli/sessions.db");
        crate::door::make_dir(store.parent().unwrap()).unwrap();
        crate::door::write(&store, "fabricated").unwrap();
        let target = foreign.path().join("foreign-wal");
        crate::standin_process::foreign_write(&target, "fabricated");
        crate::door::symlink(&target, store.with_file_name("sessions.db-wal")).unwrap();
        let env = vec![("XDG_DATA_HOME".to_owned(), run.path().display().to_string())];
        assert!(
            devin_store_path(false, &env).is_err(),
            "a foreign SQLite sidecar was accepted"
        );
    }

    #[test]
    fn muse_reads_and_compaction_copy_no_refresh_keys() {
        let root = crate::door::made("cf-test-muse-login-").unwrap();
        let home = root.path().join("owner");
        let scratch = root.path().join("run");
        crate::door::make_dir(home.join(".config/muse")).unwrap();
        crate::door::make_dir(home.join(".local/share/muse/model-catalog")).unwrap();
        crate::door::write(
            home.join(".config/muse/auth.json"),
            r#"{"providers":{"meta":{"storage":"keychain","refreshToken":"fake","nested":[{"ReFrEsH_secret":"fake"}],"access":"kept"}}}"#,
        ).unwrap();
        let auth = std::fs::read_to_string(home.join(".config/muse/auth.json")).unwrap();
        login_in_keychain(&auth).unwrap();
        // A later owner change must not replace the login the caller checked in memory.
        crate::door::write(
            home.join(".config/muse/auth.json"),
            "changed after the read",
        )
        .unwrap();
        copy_muse_into(&home, &scratch, &auth).unwrap();
        let copied: Value =
            serde_json::from_slice(&std::fs::read(scratch.join("config/muse/auth.json")).unwrap())
                .unwrap();
        assert!(
            copied["providers"]["meta"].get("refreshToken").is_none(),
            "refresh key was copied"
        );
        assert!(copied["providers"]["meta"]["nested"][0]
            .get("ReFrEsH_secret")
            .is_none());
        assert_eq!(copied["providers"]["meta"]["access"], "kept");
    }

    #[test]
    fn a_login_held_anywhere_but_the_keychain_is_not_copied() {
        // Key names only, as `auth.json` has them: `providers.<name>.storage` says where the secret is.
        let kept = r#"{"schema_version":2,"providers":{"meta":{"storage":"keychain","mechanism":"oauth"}}}"#;
        assert_eq!(login_in_keychain(kept), Ok(()));
        for held in [
            r#"{"providers":{"meta":{"storage":"keychain_fallback_file"}}}"#,
            r#"{"providers":{"meta":{"storage":"keychain"},"other":{"storage":"file"}}}"#,
            r#"{"providers":{"meta":{"mechanism":"oauth"}}}"#,
            r#"{"providers":{}}"#,
            r#"{}"#,
            "not json",
        ] {
            let refused = login_in_keychain(held).expect_err(held);
            assert!(refused.contains("not copied"), "{refused}");
            assert!(
                !refused.contains("fallback_file") && !refused.contains("file\""),
                "{refused}"
            );
        }
    }

    #[test]
    fn the_scratch_folder_goes_when_the_run_fails_as_when_it_ends() {
        let fill = |folder: &Path| {
            crate::door::make_dir(folder.join("config/muse")).unwrap();
            crate::door::write(folder.join("config/muse/auth.json"), "{}").unwrap();
        };
        let scratch = Scratch::made("muse-reads-test-").unwrap();
        let folder = scratch.path().to_path_buf();
        fill(&folder);
        drop(scratch);
        assert!(!folder.exists(), "removed at the end");
        let failing = std::panic::catch_unwind(|| {
            let scratch = Scratch::made("muse-reads-test-").unwrap();
            fill(scratch.path());
            std::panic::panic_any(scratch.path().to_path_buf());
        });
        let folder = failing
            .unwrap_err()
            .downcast::<std::path::PathBuf>()
            .unwrap();
        assert!(!folder.exists(), "removed on a failed assertion too");
    }

    #[cfg(unix)]
    #[test]
    fn a_file_is_copied_with_the_mode_it_had_into_folders_only_its_owner_enters() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let root = crate::door::made("cf-test-").unwrap();
        let source = root.path().join("auth.json");
        crate::door::write(&source, "{}").unwrap();
        crate::door::set_permissions(&source, std::fs::Permissions::from_mode(0o600)).unwrap();
        let target = root.path().join("scratch/config/muse/auth.json");
        copy_kept(&source, &target).unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "{}");
        assert_eq!(mode(&target), 0o600, "a login file stays the owner's alone");
        for folder in ["scratch", "scratch/config", "scratch/config/muse"] {
            assert_eq!(mode(&root.path().join(folder)), 0o700, "{folder}");
        }
        // A file that was readable stays so, and a folder copies file by file.
        let catalog = root.path().join("model-catalog");
        crate::door::make_dir(catalog.join("inner")).unwrap();
        crate::door::write(catalog.join("rows.json"), "[]").unwrap();
        crate::door::write(catalog.join("inner/more.json"), "[]").unwrap();
        crate::door::set_permissions(
            catalog.join("rows.json"),
            std::fs::Permissions::from_mode(0o644),
        )
        .unwrap();
        let copied = root.path().join("scratch/data/model-catalog");
        copy_folder_kept(&catalog, &copied).unwrap();
        assert_eq!(mode(&copied.join("rows.json")), 0o644);
        assert!(copied.join("inner/more.json").is_file());
    }

    #[test]
    fn a_run_of_muse_copies_the_login_file_and_the_model_catalog_and_nothing_else_of_the_config() {
        let root = crate::door::made("cf-test-").unwrap();
        let (home, scratch) = (root.path().join("home"), root.path().join("scratch"));
        let config = home.join(".config/muse");
        let catalog = home.join(".local/share/muse/model-catalog");
        crate::door::make_dir(&config).unwrap();
        crate::door::make_dir(&catalog).unwrap();
        // The files of the human's folder: the login, the settings and their backup, what it
        // trusts, a lock; and the one cache.
        for name in [
            "auth.json",
            "settings.json",
            "settings.json.bak",
            "trust.json",
            ".auth.json.lock",
        ] {
            crate::door::write(config.join(name), "{}").unwrap();
        }
        crate::door::write(catalog.join("6d657461__p746268.json"), "{}").unwrap();
        // Something else of the data folder, a session, which is the human's.
        crate::door::make_dir(home.join(".local/share/muse/sessions")).unwrap();
        crate::door::write(home.join(".local/share/muse/sessions/one.jsonl"), "{}").unwrap();
        let auth = std::fs::read_to_string(config.join("auth.json")).unwrap();
        copy_muse_into(&home, &scratch, &auth).unwrap();
        let mut found: Vec<String> = Vec::new();
        let mut folders = vec![scratch.clone()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).unwrap().flatten() {
                if entry.path().is_dir() {
                    folders.push(entry.path());
                } else {
                    // Named with `/` between folders, on Windows too (T-829, zeewin2).
                    let name = entry.path().strip_prefix(&scratch).unwrap().to_owned();
                    let parts: Vec<String> = name
                        .components()
                        .map(|part| part.as_os_str().to_string_lossy().into_owned())
                        .collect();
                    found.push(parts.join("/"));
                }
            }
        }
        found.sort();
        assert_eq!(
            found,
            [
                "config/muse/auth.json",
                "data/muse/model-catalog/6d657461__p746268.json"
            ]
        );
    }
}
