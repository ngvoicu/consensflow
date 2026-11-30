//! Where the live kit keeps the test home agy is signed in on (T-1861), and how a run uses it.
//! agy's login is a file in the home it runs on, so a person signs in once to a kept home, and
//! runs of the kit run agy **in that home as it stands**, `HOME` pointed at it: the kit copies,
//! reads and prints no login, and never looks at the owner's own `~/.gemini` (review T-1881).
//! Whether agy is signed in is asked of agy itself in the kept home (`agy models`). The kept home
//! is a folder of test files of the person's own, which the kit never makes ([`default_in`], or
//! the one `CF_AGY_HOME` names). This is the one place that names it; nothing else spells it.
//!
//! The program is run from a copy of the owner's, in a folder of the kit's own beside the kept
//! home ([`own_copy`]): agy updates itself (1.5.13 became 1.5.14 on the owner's Mac during a
//! run, from a cause not found), and a copy is all an update can replace. What a run leaves in
//! the kept home of its own conversations is cleared when it ends ([`conversations`],
//! [`clear_since`]).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::door::source::{Account, Purpose, Source};
use crate::door::AGY_CONVERSATION_FOLDERS as CONVERSATION_FOLDERS;
use crate::process::Run;
use crate::{Error, Result};

/// The name of the copy of agy's program in the kit's folder; `agy` there is the launcher.
pub const PROGRAM: &str = "agy-program";

/// The variable the launcher runs the program by, and the rig gives its daemon.
pub const LAUNCHER_VARIABLE: &str = "CF_TEST_AGY";

/// The folder of the kit's kept homes, in the user's home.
pub const KEPT_HOMES: &str = "consensflow-kit-homes";

/// The name of agy's kept home in it, the platform's own.
const KEPT_NAME: &str = if cfg!(windows) { "agy-win" } else { "agy-mac" };

/// agy's kept home where `CF_AGY_HOME` names none: below `user`'s own home.
pub fn default_in(user: &Path) -> PathBuf {
    user.join(KEPT_HOMES).join(KEPT_NAME)
}

/// The kept home the kit's runs use for agy: `CF_AGY_HOME` where it is set, else
/// [`default_in`] `user`'s home. A home that is `user`'s own, or holds the `.gemini` of it, is
/// refused ([`kept_from`]).
pub fn kept(user: &Path) -> Result<PathBuf> {
    kept_from(
        user,
        crate::process::own_var("CF_AGY_HOME")
            .filter(|path| !path.is_empty())
            .map(PathBuf::from),
    )
}

/// [`kept`], for the override `over` (what `CF_AGY_HOME` names): refused where it is `user`'s own
/// home, or a place whose `.gemini` is the one of `user`'s own, by any spelling or link
/// (T-1885 finding 1: an override naming the personal home became the window's `HOME`).
pub fn kept_from(user: &Path, over: Option<PathBuf>) -> Result<PathBuf> {
    let named = if over.is_some() {
        "CF_AGY_HOME names"
    } else {
        "the default kept home is"
    };
    let over = over.unwrap_or_else(|| default_in(user));
    let real = |path: &Path| PathBuf::from(resolved(path).name().to_lowercase());
    let (theirs, kept) = (real(user), real(&over));
    // The personal home itself has the personal `.gemini` in it, which is what the second test
    // says of it.
    let personal = theirs.join(".gemini");
    if kept.starts_with(&personal) || real(&over.join(".gemini")) == real(&user.join(".gemini")) {
        return Err(Error::Daemon(format!(
            "{named} {}, which is the owner's own home or holds the owner's own .gemini: a kept home is a folder of test files only",
            over.display()
        )));
    }
    Ok(over)
}

/// `path` followed through every link of it that is there, with its `.` and `..` words settled
/// where the rest is not there yet. A look at where a place of the account's leads, never at
/// what it holds.
fn resolved(path: &Path) -> Source {
    use std::path::Component;
    let account = Account::this();
    if let Ok(found) = account.named(path, Purpose::Guard).real() {
        return found;
    }
    let mut settled = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                settled.pop();
            }
            Component::CurDir => {}
            other => settled.push(other),
        }
    }
    // The longest part that is there is followed through its links, the rest is appended.
    let mut tail = Vec::new();
    let mut head = settled.clone();
    while !head.as_os_str().is_empty() {
        if let Ok(found) = account.named(&head, Purpose::Guard).real() {
            return tail
                .iter()
                .rev()
                .fold(found, |place: Source, part: &String| place.join(part));
        }
        match head
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
        {
            Some(name) => {
                tail.push(name);
                head.pop();
            }
            None => break,
        }
    }
    account.named(settled, Purpose::Guard)
}

/// What a run holds of the kept home while it uses it: the home is one run's at a time, which
/// keeps one run's clean-up from taking another's conversations (T-1885 finding 14). Taken with
/// a lock on a file of the kit's own in the kept home; given back when this is dropped, or the
/// process ends.
#[derive(Debug)]
pub struct Hold {
    _file: Option<std::fs::File>,
}

impl Drop for Hold {
    fn drop(&mut self) {
        // Said, not left to the close: a program started by another thread meanwhile still
        // holds the file between its fork and its exec, and the lock with it. A close that
        // follows gives it back where this fails.
        if let Some(file) = &self._file {
            let _ = file.unlock();
        }
    }
}

/// Takes the kept home `kept` for one run: refused where another run holds it.
pub fn hold(kept: &Path) -> Result<Hold> {
    crate::door::kept::register(kept)?;
    let file = crate::door::Door::of_run().agy_run_lock(kept)?;
    if let Some(file) = &file {
        file.try_lock().map_err(|why| {
            Error::Daemon(format!(
                "agy's kept home {} is another run's now ({why}): a kept home is one run's at a time",
                kept.display()
            ))
        })?;
    }
    Ok(Hold { _file: file })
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
    let copy = folder.path().join(PROGRAM);
    Account::this()
        .program(owner, Purpose::Seed)
        .clone_into(&copy)?;
    // The copy is agy, whatever its name: a window that starts it is asked for agy's switches.
    crate::door::register_wrapper(&copy, "agy");
    // The launcher the product's daemon finds as `agy` there: a script that runs the program by
    // the variable the rig's stand-ins use, with the mark beside it that names that program, which
    // is how the product tells the kit's own launcher from an installation's (a variable alone
    // lifts nothing, T-1903 finding 16).
    let launcher = folder.path().join("agy");
    crate::door::write_executable(
        &launcher,
        format!("#!/bin/sh\nexec \"${LAUNCHER_VARIABLE}\" \"$@\"\n"),
    )?;
    crate::door::write(
        crate::rig::stand_in_mark(&launcher),
        copy.to_string_lossy().into_owned(),
    )?;
    Ok((folder, copy))
}

/// Whether agy, the program `program`, is signed in on `kept` as its own `HOME`: what `agy
/// models` says there, which lists models only for a signed-in agy and says "Please sign in to
/// view available models" otherwise (1.5.13). The login is never opened; nothing of the owner's
/// home is looked at.
pub fn signed_in(program: &Path, kept: &Path) -> Result<bool> {
    crate::door::kept::register(kept)?;
    let ran = Run::harness("agy", program)
        .arg("models")
        .var("HOME", kept)
        .limit(Duration::from_secs(60))
        .run();
    Ok(ran.is_ok_and(|ran| {
        ran.code == Some(0)
            && !ran.stdout.trim().is_empty()
            && !ran.output().to_lowercase().contains("sign in")
    }))
}

/// The entries of the conversation folders of `kept` (`folder/name`), as they are now. A folder
/// that is not there has none; one that is there and cannot be listed is an error, never an
/// empty list: a baseline that is not whole would make every later entry the run's own
/// (T-1885 finding 14).
pub fn conversations(kept: &Path) -> Result<BTreeSet<String>> {
    let app = kept.join(".gemini").join("antigravity-cli");
    let mut entries = BTreeSet::new();
    for folder in CONVERSATION_FOLDERS {
        let path = app.join(folder);
        let names = match Account::this().named(&path, Purpose::Guard).names() {
            Ok(names) => names,
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => continue,
            Err(source) => {
                return Err(Error::File {
                    action: "list",
                    path,
                    source,
                })
            }
        };
        for name in names {
            if let Some(name) = name.to_str() {
                entries.insert(format!("{folder}/{name}"));
            }
        }
    }
    Ok(entries)
}

/// Takes away the entries of the conversation folders of `kept` that are not in `before` and
/// that this run made (made at or after `since`): the files the run that began with `before`
/// made of its own conversations, and nothing else (the login, the settings, the onboarding, an
/// earlier conversation stay). Each goes through the door, which asks both. What it took away,
/// by `folder/name`; an error where the folders cannot be listed now, with nothing taken.
pub fn clear_since(
    kept: &Path,
    before: &BTreeSet<String>,
    since: std::time::SystemTime,
) -> Result<Vec<String>> {
    let door = crate::door::Door::of_run();
    Ok(conversations(kept)?
        .difference(before)
        .filter(|entry| {
            matches!(
                door.remove_conversation(kept, entry, before, since),
                crate::door::Removed::Removed(_) | crate::door::Removed::Said(_)
            )
        })
        .cloned()
        .collect())
}

/// What the person types to make `home` and sign agy in on it (Google OAuth, then `/exit`): in
/// a terminal on the Mac, in PowerShell on Windows.
pub fn sign_in(home: &Path) -> String {
    if cfg!(windows) {
        let home = home.display().to_string().replace('\'', "''");
        format!(
            "New-Item -ItemType Directory -Force '{home}' | Out-Null; $env:USERPROFILE='{home}'; $env:HOME='{home}'; agy"
        )
    } else {
        let home = home.display().to_string().replace('\'', "'\\''");
        format!("mkdir -p '{home}' && HOME='{home}' agy")
    }
}

/// Why no run starts on the kept home `home`, which is missing or holds no login.
pub fn missing(home: &Path) -> String {
    format!(
        "agy is not signed in on its kept home {}, which the kit does not make: make it and sign agy in there with `{}`, or name another folder of test files with CF_AGY_HOME",
        home.display(),
        sign_in(home)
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
        crate::door::write(&program, text).unwrap();
        crate::door::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        program
    }

    /// The default is the platform's own folder in the user's home; the command makes it and
    /// signs agy in there, with a quote in the path kept a character of it.
    #[test]
    fn the_default_kept_home_is_the_users_own_and_its_command_makes_it() {
        let name = if cfg!(windows) { "agy-win" } else { "agy-mac" };
        let home = default_in(Path::new("/home/p"));
        assert_eq!(home, Path::new("/home/p/consensflow-kit-homes").join(name));
        let command = sign_in(Path::new("/home/o'p/kept"));
        if cfg!(windows) {
            assert!(command.contains("'/home/o''p/kept'"), "{command}");
        } else {
            assert_eq!(
                command,
                r"mkdir -p '/home/o'\''p/kept' && HOME='/home/o'\''p/kept' agy"
            );
        }
    }

    /// Blocker 1: signed in is what agy says in the kept home, and the owner's home is never
    /// asked: a `.gemini` in the owner's home changes nothing, and the kept home's marker is not
    /// read by the kit.
    #[cfg(unix)]
    #[test]
    fn signed_in_is_asked_of_agy_in_the_kept_home_alone() {
        let programs = crate::door::made("cf-agy-home-").unwrap();
        let program = stand_in(programs.path());
        let owner = crate::door::made("cf-agy-home-").unwrap();
        crate::door::make_dir(owner.path().join(".gemini/antigravity-cli")).unwrap();
        crate::door::write(
            owner
                .path()
                .join(".gemini/antigravity-cli/antigravity-oauth-token"),
            "owner",
        )
        .unwrap();
        let kept = crate::door::made("cf-agy-home-").unwrap();
        assert!(
            !signed_in(&program, kept.path()).unwrap(),
            "the owner's login is not the kept home's"
        );
        let app = kept.path().join(".gemini/antigravity-cli");
        crate::door::make_dir(&app).unwrap();
        crate::door::write(app.join("antigravity-oauth-token"), "x").unwrap();
        assert!(signed_in(&program, kept.path()).unwrap());
    }

    /// Blocker 2: the program the kit runs is a copy, so that an update can only replace it.
    #[cfg(unix)]
    #[test]
    fn the_program_is_run_from_a_copy_an_update_can_only_replace() {
        let programs = crate::door::made("cf-agy-home-").unwrap();
        let owner = stand_in(programs.path());
        let before = std::fs::read(&owner).unwrap();
        let (_folder, copy) = own_copy(&owner).unwrap();
        assert_ne!(copy, owner);
        let ran = Run::harness("agy", &copy).arg("--version").run().unwrap();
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
        let kept = crate::door::made("cf-agy-home-").unwrap();
        let app = kept.path().join(".gemini/antigravity-cli");
        for folder in [
            "conversations",
            "brain",
            "annotations",
            "presence",
            "implicit",
            "cache",
        ] {
            crate::door::make_dir(app.join(folder)).unwrap();
        }
        crate::door::write(app.join("antigravity-oauth-token"), "login").unwrap();
        crate::door::write(app.join("settings.json"), "{}").unwrap();
        crate::door::write(app.join("conversations/old.db"), "old").unwrap();
        crate::door::make_dir(app.join("brain/old/logs")).unwrap();
        let _hold = hold(kept.path()).unwrap();
        let before = conversations(kept.path()).unwrap();
        assert!(before.contains("conversations/old.db") && before.contains("brain/old"));
        crate::door::write(app.join("conversations/new.db"), "new").unwrap();
        crate::door::make_dir(app.join("brain/new/logs")).unwrap();
        crate::door::write(app.join("brain/new/logs/t.jsonl"), "{}").unwrap();
        crate::door::write(app.join("annotations/new.pbtxt"), "a").unwrap();
        crate::door::write(app.join("presence/new.lock"), "").unwrap();
        crate::door::write(app.join("implicit/new.pb"), "").unwrap();
        crate::door::write(app.join("cache/onboarding.json"), "{}").unwrap();
        let cleared = clear_since(
            kept.path(),
            &before,
            std::time::SystemTime::from(jiff::Timestamp::now()) - Duration::from_secs(60),
        )
        .unwrap();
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

    /// T-1885 finding 1: an override that names the personal home, or a place that holds the
    /// personal `.gemini`, is no kept home, by any spelling or link.
    #[cfg(unix)]
    #[test]
    fn a_kept_home_override_that_is_the_personal_home_is_refused() {
        let user = crate::door::made("cf-agy-home-").unwrap();
        crate::door::make_dir(user.path().join(".gemini")).unwrap();
        let other = crate::door::made("cf-agy-home-").unwrap();
        // The home itself, a path below its .gemini, and a link whose .gemini is the personal one.
        let alias = other.path().join("alias");
        crate::door::make_dir(&alias).unwrap();
        crate::door::symlink(user.path().join(".gemini"), alias.join(".gemini")).unwrap();
        for over in [
            user.path().to_path_buf(),
            user.path().join(".gemini"),
            user.path().join(".gemini/antigravity-cli"),
            user.path().join("sub/..").to_path_buf(),
            alias,
        ] {
            let refused = kept_from(user.path(), Some(over.clone()));
            assert!(
                refused.is_err(),
                "{} was taken as a kept home",
                over.display()
            );
        }
        // A folder of test files elsewhere is one, and the default is the Mac's.
        assert_eq!(
            kept_from(user.path(), Some(other.path().join("kit"))).unwrap(),
            other.path().join("kit")
        );
        assert_eq!(
            kept_from(user.path(), None).unwrap(),
            default_in(user.path())
        );
        // A default whose `.gemini` is the personal one is refused as an override is.
        let linked = crate::door::made("cf-agy-home-").unwrap();
        let own = linked.path().join("owner");
        crate::door::make_dir(own.join(".gemini")).unwrap();
        crate::door::make_dir(default_in(&own)).unwrap();
        crate::door::symlink(own.join(".gemini"), default_in(&own).join(".gemini")).unwrap();
        let refused = kept_from(&own, None).unwrap_err().to_string();
        assert!(refused.contains("the default kept home is"), "{refused}");
    }

    /// A hold given back is given back whatever else still has the lock's file open: a program
    /// another thread starts holds every open file of the run's between its fork and its exec,
    /// and a lock that lasted as long as that refused the next run of the home.
    #[test]
    fn a_hold_given_back_is_free_though_its_file_is_still_open_elsewhere() {
        let kept = crate::door::made("cf-agy-home-").unwrap();
        let first = hold(kept.path()).unwrap();
        // The same open file, as a forked child has it.
        let elsewhere = first._file.as_ref().unwrap().try_clone().unwrap();
        drop(first);
        let _second = hold(kept.path()).unwrap();
        drop(elsewhere);
    }

    /// T-1885 finding 14: an entry the run has no evidence of making stays, though it is not in
    /// the baseline.
    #[test]
    fn an_entry_made_before_the_run_began_is_never_the_runs_to_clear() {
        let kept = crate::door::made("cf-agy-home-").unwrap();
        let app = kept.path().join(".gemini/antigravity-cli");
        crate::door::make_dir(app.join("conversations")).unwrap();
        crate::door::write(app.join("conversations/unlisted.db"), "x").unwrap();
        let _hold = hold(kept.path()).unwrap();
        let later = std::time::SystemTime::from(jiff::Timestamp::now()) + Duration::from_secs(3600);
        let cleared = clear_since(kept.path(), &BTreeSet::new(), later).unwrap();
        assert!(cleared.is_empty(), "{cleared:?}");
        assert!(app.join("conversations/unlisted.db").is_file());
    }

    /// The doors take the lock and the removals in a registered kept home alone, by where each
    /// conversation folder really is: a home never registered loses nothing, a folder linked out
    /// of it loses nothing, and a lock that is a link is not followed.
    #[cfg(unix)]
    #[test]
    fn nothing_is_taken_or_removed_outside_a_registered_kept_home() {
        let since = std::time::SystemTime::from(jiff::Timestamp::now()) - Duration::from_secs(60);
        let entry_in = |home: &Path| {
            let file = home.join(".gemini/antigravity-cli/conversations/new.db");
            crate::door::write(&file, "new").unwrap();
            file
        };
        // A home never registered.
        let unknown = crate::door::made("cf-agy-unknown-").unwrap();
        let file = entry_in(unknown.path());
        let cleared = clear_since(unknown.path(), &BTreeSet::new(), since).unwrap();
        assert!(cleared.is_empty() && file.is_file(), "{cleared:?}");
        assert!(crate::door::Door::of_run()
            .agy_run_lock(unknown.path())
            .is_err());
        // A registered home whose conversation folder leads out of it.
        let kept = crate::door::made("cf-agy-linked-").unwrap();
        let elsewhere = crate::door::made("cf-agy-elsewhere-").unwrap();
        let outside = elsewhere.path().join("new.db");
        crate::door::write(&outside, "theirs").unwrap();
        let app = kept.path().join(".gemini/antigravity-cli");
        crate::door::make_dir(&app).unwrap();
        crate::door::symlink(elsewhere.path(), app.join("conversations")).unwrap();
        crate::door::kept::register(kept.path()).unwrap();
        let cleared = clear_since(kept.path(), &BTreeSet::new(), since).unwrap();
        assert!(cleared.is_empty() && outside.is_file(), "{cleared:?}");
        // A lock that is a link.
        let linked = crate::door::made("cf-agy-lock-").unwrap();
        crate::door::symlink(&outside, linked.path().join(crate::door::AGY_RUN_LOCK)).unwrap();
        assert!(hold(linked.path()).is_err());
    }
}
