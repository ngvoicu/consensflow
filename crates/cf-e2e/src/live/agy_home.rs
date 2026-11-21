//! Where the live kit keeps the test home agy is signed in on (T-1861), and how a run uses it.
//! agy's login is a file in the home it runs on, so a person signs in once to a kept home, and
//! runs of the kit run agy **in that home as it stands**, `HOME` pointed at it: the kit copies,
//! reads and prints no login, and never looks at the owner's own `~/.gemini` (review T-1881).
//! Whether agy is signed in is asked of agy itself in the kept home (`agy models`). The kept home
//! lives outside every `.runs` folder, which a landing deletes. This is the one place that
//! names it; nothing else spells the path.
//!
//! The program is run from a copy of the owner's, in a folder of the kit's own beside the kept
//! home ([`own_copy`]): agy updates itself (1.5.13 became 1.5.14 on the owner's Mac during a
//! run, from a cause not found), and a copy is all an update can replace. What a run leaves in
//! the kept home of its own conversations is cleared when it ends ([`conversations`],
//! [`clear_since`]).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::door::AGY_CONVERSATION_FOLDERS as CONVERSATION_FOLDERS;
use crate::process::{own_var, Run};
use crate::{Error, Result};

/// The folder of the kept homes, beside the trees, under the person's `consensflow-trees`.
pub const KEPT_HOMES: &str = ".kit-homes";

/// The kept home the kit's runs copy agy's login from: `CF_AGY_HOME` where it is set, else the
/// Mac's under the `consensflow-trees` folder of `user`'s home.
pub fn kept(user: &Path) -> PathBuf {
    crate::process::own_var("CF_AGY_HOME")
        .filter(|path| !path.is_empty())
        .map_or_else(
            || {
                mac(&user
                    .join("Projects")
                    .join("ngvoicu")
                    .join("consensflow-trees"))
            },
            PathBuf::from,
        )
}

/// The copy of `owner`'s agy program the kit runs: in a folder of its own made for the run
/// through the door (taken away with the run), made before any probe. The owner's program is
/// only read. An update of agy can replace the copy and nothing of the owner's.
pub fn own_copy(owner: &Path) -> Result<(crate::door::Made, PathBuf)> {
    let folder = crate::door::made("consensflow-live-agy-").map_err(|source| Error::File {
        action: "make a folder in",
        path: std::env::temp_dir(),
        source,
    })?;
    let copy = folder.path().join("agy");
    crate::door::copy_cloning(owner, &copy)?;
    Ok((folder, copy))
}

/// Whether agy, the program `program`, is signed in on `kept` as its own `HOME`: what `agy
/// models` says there, which lists models only for a signed-in agy and says "Please sign in to
/// view available models" otherwise (1.5.13). The login is never opened; nothing of the owner's
/// home is looked at.
pub fn signed_in(program: &Path, kept: &Path) -> bool {
    let path = own_var("PATH").unwrap_or_default();
    let ran = Run::new(program)
        .arg("models")
        .var("HOME", kept)
        .var("PATH", path)
        .var("AGY_CLI_DISABLE_AUTO_UPDATE", "1")
        .limit(Duration::from_secs(60))
        .run();
    ran.is_ok_and(|ran| {
        ran.code == Some(0)
            && !ran.stdout.trim().is_empty()
            && !ran.output().to_lowercase().contains("sign in")
    })
}

/// The entries of the conversation folders of `kept` (`folder/name`), as they are now.
pub fn conversations(kept: &Path) -> BTreeSet<String> {
    let app = kept.join(".gemini").join("antigravity-cli");
    let mut entries = BTreeSet::new();
    for folder in CONVERSATION_FOLDERS {
        let Ok(read) = fs::read_dir(app.join(folder)) else {
            continue;
        };
        for entry in read.flatten() {
            if let Some(name) = entry.file_name().to_str() {
                entries.insert(format!("{folder}/{name}"));
            }
        }
    }
    entries
}

/// Takes away the entries of the conversation folders of `kept` that are not in `before`: the
/// files the run that began with `before` made of its own conversations, and nothing else (the
/// login, the settings, the onboarding, an earlier conversation stay). Each goes through the
/// door, which asks that the entry was not there when the run began ([`Door::remove_conversation`]).
/// What it took away, by `folder/name`.
pub fn clear_since(kept: &Path, before: &BTreeSet<String>) -> Vec<String> {
    let door = crate::door::Door::of_run();
    conversations(kept)
        .difference(before)
        .filter(|entry| {
            matches!(
                door.remove_conversation(kept, entry, before),
                crate::door::Removed::Removed(_) | crate::door::Removed::Said(_)
            )
        })
        .cloned()
        .collect()
}

/// The Mac's kept home for agy, under `trees`.
pub fn mac(trees: &Path) -> PathBuf {
    trees.join(KEPT_HOMES).join("agy-mac")
}

/// The Windows kept home for agy, in the profile of the machine's user (`profile`, as
/// `%USERPROFILE%`): a folder of test files only, apart from the person's own `%USERPROFILE%`.
pub fn windows(profile: &str) -> String {
    format!(r"{profile}\consensflow-kit-homes\agy-win")
}

/// What the person types in Terminal on the Mac to sign agy in on `home`: Google OAuth, then `/exit`.
pub fn mac_sign_in(home: &Path) -> String {
    format!("HOME='{}' agy", home.display())
}

/// What the person types in PowerShell on Windows to sign agy in on `home`.
pub fn windows_sign_in(home: &str) -> String {
    format!(
        "New-Item -ItemType Directory -Force '{home}' | Out-Null; $env:USERPROFILE='{home}'; $env:HOME='{home}'; agy"
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[cfg(unix)]
    /// A shell program standing in for agy: `models` lists a model where the home it runs on holds
    /// a login marker and says to sign in where it does not; `--version` replaces the program
    /// itself, as a self-update does.
    pub(crate) fn stand_in(folder: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt as _;
        let program = folder.join("agy");
        let text = "#!/bin/sh\ncase \"$1\" in\n  models) if [ -f \"$HOME/.gemini/antigravity-cli/antigravity-oauth-token\" ]; then echo 'gpt-oss-120b-medium'; else echo 'Please sign in to view available models'; fi ;;\n  --version) printf '#!/bin/sh\\necho updated\\n' > \"$0\"; echo 'agy 1.5.99' ;;\nesac\n";
        std::fs::write(&program, text).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        program
    }

    #[test]
    fn the_kept_homes_are_outside_every_runs_folder_and_the_commands_name_them() {
        let home = mac(Path::new("/t/consensflow-trees"));
        assert_eq!(home, Path::new("/t/consensflow-trees/.kit-homes/agy-mac"));
        assert!(!home.to_string_lossy().contains(".runs"));
        assert_eq!(
            mac_sign_in(&home).replace('\\', "/"),
            "HOME='/t/consensflow-trees/.kit-homes/agy-mac' agy"
        );
        let win = windows(r"C:\Users\AGV");
        assert_eq!(win, r"C:\Users\AGV\consensflow-kit-homes\agy-win");
        assert!(windows_sign_in(&win).ends_with("; agy"));
        assert!(windows_sign_in(&win).contains(&win));
    }

    /// Blocker 1: signed in is what agy says in the kept home, and the owner's home is never
    /// asked: a `.gemini` in the owner's home changes nothing, and the kept home's marker is not
    /// read by the kit.
    #[cfg(unix)]
    #[test]
    fn signed_in_is_asked_of_agy_in_the_kept_home_alone() {
        let programs = tempfile::tempdir().unwrap();
        let program = stand_in(programs.path());
        let owner = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(owner.path().join(".gemini/antigravity-cli")).unwrap();
        std::fs::write(
            owner
                .path()
                .join(".gemini/antigravity-cli/antigravity-oauth-token"),
            "owner",
        )
        .unwrap();
        let kept = tempfile::tempdir().unwrap();
        assert!(
            !signed_in(&program, kept.path()),
            "the owner's login is not the kept home's"
        );
        let app = kept.path().join(".gemini/antigravity-cli");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("antigravity-oauth-token"), "x").unwrap();
        assert!(signed_in(&program, kept.path()));
    }

    /// Blocker 2: the program the kit runs is a copy, so that an update can only replace it.
    #[cfg(unix)]
    #[test]
    fn the_program_is_run_from_a_copy_an_update_can_only_replace() {
        let programs = tempfile::tempdir().unwrap();
        let owner = stand_in(programs.path());
        let before = std::fs::read(&owner).unwrap();
        let (_folder, copy) = own_copy(&owner).unwrap();
        assert_ne!(copy, owner);
        let ran = Run::new(&copy).arg("--version").run().unwrap();
        assert!(ran.stdout.contains("1.5.99"));
        assert_eq!(
            std::fs::read_to_string(&copy).unwrap(),
            "#!/bin/sh\necho updated\n",
            "the copy was the one replaced"
        );
        assert_eq!(
            std::fs::read(&owner).unwrap(),
            before,
            "the owner's program is as it was"
        );
    }

    /// What a run leaves of its conversations is cleared and nothing else.
    #[test]
    fn a_run_clears_its_own_conversations_and_keeps_the_login_and_the_earlier_ones() {
        let kept = tempfile::tempdir().unwrap();
        let app = kept.path().join(".gemini/antigravity-cli");
        for folder in [
            "conversations",
            "brain",
            "annotations",
            "presence",
            "implicit",
            "cache",
        ] {
            std::fs::create_dir_all(app.join(folder)).unwrap();
        }
        std::fs::write(app.join("antigravity-oauth-token"), "login").unwrap();
        std::fs::write(app.join("settings.json"), "{}").unwrap();
        std::fs::write(app.join("conversations/old.db"), "old").unwrap();
        std::fs::create_dir_all(app.join("brain/old/logs")).unwrap();
        let before = conversations(kept.path());
        assert!(before.contains("conversations/old.db") && before.contains("brain/old"));
        std::fs::write(app.join("conversations/new.db"), "new").unwrap();
        std::fs::create_dir_all(app.join("brain/new/logs")).unwrap();
        std::fs::write(app.join("brain/new/logs/t.jsonl"), "{}").unwrap();
        std::fs::write(app.join("annotations/new.pbtxt"), "a").unwrap();
        std::fs::write(app.join("presence/new.lock"), "").unwrap();
        std::fs::write(app.join("implicit/new.pb"), "").unwrap();
        std::fs::write(app.join("cache/onboarding.json"), "{}").unwrap();
        let cleared = clear_since(kept.path(), &before);
        assert_eq!(cleared.len(), 5, "{cleared:?}");
        for gone in [
            "conversations/new.db",
            "brain/new",
            "annotations/new.pbtxt",
            "presence/new.lock",
            "implicit/new.pb",
        ] {
            assert!(!app.join(gone).exists(), "{gone}");
        }
        for stays in [
            "antigravity-oauth-token",
            "settings.json",
            "conversations/old.db",
            "brain/old/logs",
            "cache/onboarding.json",
        ] {
            assert!(app.join(stays).exists(), "{stays}");
        }
        assert_eq!(
            std::fs::read_to_string(app.join("antigravity-oauth-token")).unwrap(),
            "login"
        );
    }
}
