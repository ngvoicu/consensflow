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

/// The name of the copy of agy's program in the kit's folder; `agy` there is the launcher, on
/// Windows the copy itself (`agy.exe`: a program there is found by its extension, and agy starts
/// as a native program, so it needs no launcher of a script's kind).
pub const PROGRAM: &str = if cfg!(windows) {
    "agy.exe"
} else {
    "agy-program"
};

/// The name of the file that runs the copy under what denies it the Keychain's utility, on a
/// Mac ([`confined_launcher`]).
#[cfg(target_os = "macos")]
const CONFINED: &str = "agy-confined";

/// The program in `folder`, a folder of [`own_copy`], that every start of agy there runs: on a
/// Mac the launcher that denies it `/usr/bin/security`, elsewhere the copy itself.
pub fn started_in(folder: &Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    return folder.join(CONFINED);
    #[cfg(not(target_os = "macos"))]
    folder.join(PROGRAM)
}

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
/// only read. An update of agy can replace the copy and nothing of the owner's. What it gives
/// beside the folder is the program every start runs ([`started_in`]).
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
    // The copy is agy, whatever its name: a window that starts it is asked for agy's switches,
    // and on a Mac it is refused, for only its confined launcher starts it there.
    crate::door::register_wrapper(&copy, "agy");
    #[cfg(target_os = "macos")]
    let started = confined_launcher(
        folder.path(),
        &copy,
        Path::new(crate::door::keychain::UTILITY),
    )?;
    #[cfg(not(target_os = "macos"))]
    let started = copy.clone();
    // On Windows the copy is the launcher: `agy.exe` in the folder, with the mark beside it that
    // names it. Nothing runs it under a confinement there (no sandbox of the kind a Mac has), and
    // its program is the one the variable names.
    #[cfg(windows)]
    crate::door::write(
        crate::rig::stand_in_mark(&copy),
        started.to_string_lossy().into_owned(),
    )?;
    // The launcher the product's daemon finds as `agy` there: a script that runs the program by
    // the variable the rig's stand-ins use, with the mark beside it that names that program, which
    // is how the product tells the kit's own launcher from an installation's (a variable alone
    // lifts nothing, T-1903 finding 16).
    #[cfg(not(windows))]
    {
        let launcher = folder.path().join("agy");
        crate::door::write_executable(
            &launcher,
            format!("#!/bin/sh\nexec \"${LAUNCHER_VARIABLE}\" \"$@\"\n"),
        )?;
        crate::door::write(
            crate::rig::stand_in_mark(&launcher),
            started.to_string_lossy().into_owned(),
        )?;
        // It starts agy too: the door follows it to what its variable names, as it follows a
        // rig's shim, so a start of it is held to agy's switches and confinement (T-2511, 6).
        crate::door::register_shim(&launcher, Some(LAUNCHER_VARIABLE), &started);
    }
    Ok((folder, started))
}

/// The profile `sandbox-exec` runs agy under: everything but running `denied`, which no process
/// it starts can run either, a confinement going down to every child. agy runs `/usr/bin/security`
/// by its whole path (T-2495); a `PATH` stand-in would not reach it.
fn confinement(denied: &str) -> String {
    format!("(version 1)(allow default)(deny process-exec (literal \"{denied}\"))")
}

/// `text` as one word of a Unix shell.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// A file in `folder` that runs `program` under [`confinement`] of `denied`, in its own place
/// (`exec`: the process a window or a probe started stays the one that runs agy), registered
/// with the door as the kit's confined launcher of agy.
#[cfg(target_os = "macos")]
fn confined_launcher(folder: &Path, program: &Path, denied: &Path) -> Result<PathBuf> {
    // The profile names the path in a string of its own language, which a quote would end.
    let denied = denied
        .to_str()
        .filter(|path| path.starts_with('/') && !path.contains(['"', '\\']))
        .ok_or_else(|| {
            Error::Daemon(format!(
                "agy's confinement cannot name {}",
                denied.display()
            ))
        })?;
    let launcher = folder.join(CONFINED);
    crate::door::write_executable(
        &launcher,
        format!(
            "#!/bin/sh\nexec /usr/bin/sandbox-exec -p {} {} \"$@\"\n",
            quoted(&confinement(denied)),
            quoted(&program.to_string_lossy()),
        ),
    )?;
    crate::door::register_confined(&launcher, "agy");
    Ok(launcher)
}

/// The variables that name the kept home `kept` to agy, in every start of it that reads the
/// home (the signed-in look, the version read, a model read): `HOME`, and on Windows the profile
/// agy finds its home by (`USERPROFILE`, with its two halves, which the process builder would
/// otherwise fill from scratch for a folder it did not make: T-2524, 1).
pub fn home_vars(kept: &Path) -> Vec<(&'static str, String)> {
    home_vars_on(kept, cfg!(windows))
}

/// [`home_vars`] for a program of the system `windows` says (what the tests ask on any system).
pub fn home_vars_on(kept: &Path, windows: bool) -> Vec<(&'static str, String)> {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let mut vars = vec![("HOME", text(kept))];
    if windows {
        vars.push(("USERPROFILE", text(kept)));
        if let Some((drive, path)) = crate::standin_process::drive_and_path(kept) {
            vars.push(("HOMEDRIVE", drive));
            vars.push(("HOMEPATH", path));
        }
    }
    vars
}

/// What `agy models` printed says agy is signed in: it lists models, a row each (`slug<TAB>label`),
/// and does not ask to sign in.
fn lists_models(output: &str, stdout: &str) -> bool {
    stdout.lines().any(|line| line.contains('\t')) && !output.to_lowercase().contains("sign in")
}

/// Whether agy, the program `program`, is signed in on `kept` as its own home ([`home_vars`]):
/// what `agy models` says there, which lists models only for a signed-in agy and says "Please
/// sign in to view available models" otherwise (1.5.13). The login is never opened; nothing of the
/// owner's home is looked at. A program that cannot be started, or that fails with no word about
/// signing in, is an error and no "not signed in": the person is not sent to sign in again for it.
pub fn signed_in(program: &Path, kept: &Path) -> Result<bool> {
    crate::door::kept::register(kept)?;
    let ran = Run::harness("agy", program)
        .arg("models")
        .vars(home_vars(kept))
        .limit(Duration::from_secs(60))
        .run()?;
    if lists_models(&ran.output(), &ran.stdout) && ran.code == Some(0) {
        return Ok(true);
    }
    if ran.output().to_lowercase().contains("sign in") {
        return Ok(false);
    }
    Err(Error::Daemon(format!(
        "agy models did not list models and did not ask to sign in (exit {:?}): {}",
        ran.code,
        ran.output().lines().next().unwrap_or("")
    )))
}

/// Whether the program `program` carries the word that keeps its login in a file
/// ([`super::launcher::AGY_LOGIN_IN_FILE`]): a string of agy's binary, read as bytes, never run
/// and never a login. The guard of the kit's runs on Windows (T-2523): there agy's login is the
/// Credential Manager's, which no program can be denied, and the one thing that keeps agy off it
/// is the program honouring that variable. agy 1.5.14 has no such word and 1.5.21 has it; a
/// program without it is refused, wherever it runs.
pub fn knows_file_login(program: &Path) -> Result<bool> {
    use std::io::Read as _;
    let word = super::launcher::AGY_LOGIN_IN_FILE.0.as_bytes();
    let mut file = Account::this()
        .program(program, Purpose::Guard)
        .open()
        .map_err(|source| Error::File {
            action: "read",
            path: program.to_path_buf(),
            source,
        })?;
    let mut held: Vec<u8> = Vec::new();
    let mut chunk = vec![0_u8; 1 << 20];
    loop {
        let got = file.read(&mut chunk).map_err(|source| Error::File {
            action: "read",
            path: program.to_path_buf(),
            source,
        })?;
        if got == 0 {
            return Ok(false);
        }
        held.extend_from_slice(&chunk[..got]);
        if held.windows(word.len()).any(|window| window == word) {
            return Ok(true);
        }
        // What may begin the word at the end of this chunk is kept for the next.
        let keep = held.len().min(word.len() - 1);
        held.drain(..held.len() - keep);
    }
}

/// Why no run starts on agy's program `program`, which does not know the word that keeps its login
/// in a file ([`knows_file_login`]).
pub fn without_file_login(program: &Path) -> String {
    format!(
        "{} does not carry {}, the word that keeps agy's login in a file of its home: on Windows its login would be the Credential Manager's, which the kit cannot keep it from; update agy (`agy update`) and run again",
        program.display(),
        super::launcher::AGY_LOGIN_IN_FILE.0
    )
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

/// What the person types to make `home` and sign agy in on it with `program` (Google OAuth, then
/// `/exit`): in a terminal on the Mac, in PowerShell on Windows. It looks for the word that keeps
/// agy's login in a file ([`super::launcher::AGY_LOGIN_IN_FILE`]) in that exact program first, and
/// says to update agy where it is not there, starting nothing; then it starts that program by its
/// whole path (never the bare `agy` of a search path), the login going to a file of that home, and
/// on a Mac agy runs where it cannot run `/usr/bin/security`, as the kit's own starts of it do
/// (T-2524, 2).
pub fn sign_in(home: &Path, program: &Path) -> String {
    let (name, value) = super::launcher::AGY_LOGIN_IN_FILE;
    if cfg!(windows) {
        powershell_sign_in(home, program)
    } else {
        let home = quoted(&home.display().to_string());
        let program = quoted(&program.display().to_string());
        let confined = if cfg!(target_os = "macos") {
            format!(
                "/usr/bin/sandbox-exec -p {} ",
                quoted(&confinement(crate::door::keychain::UTILITY))
            )
        } else {
            String::new()
        };
        format!(
            "if grep -qaF {name} {program}; then mkdir -p {home} && HOME={home} {name}={value} {confined}{program}; else echo {program} 'does not keep its login in a file: run it with update first, then this again'; fi"
        )
    }
}

/// The PowerShell form of [`sign_in`]. The program is looked at by `-LiteralPath` (a `[` or `]`
/// in its path is a character of it, not a wildcard) and `-CaseSensitive` (the exact bytes, as the
/// Rust scan of the kit's copy reads them), on one absolute path.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn powershell_sign_in(home: &Path, program: &Path) -> String {
    let (name, value) = super::launcher::AGY_LOGIN_IN_FILE;
    let home = home.display().to_string().replace('\'', "''");
    let program = program.display().to_string().replace('\'', "''");
    format!(
        "$p='{program}'; if (Select-String -LiteralPath $p -SimpleMatch -CaseSensitive -Quiet -Pattern '{name}') {{ New-Item -ItemType Directory -Force '{home}' | Out-Null; $env:USERPROFILE='{home}'; $env:HOME='{home}'; $env:{name}='{value}'; & $p }} else {{ \"$p does not keep its login in a file: run & '$p' update first, then this again\" }}"
    )
}

/// Why no run starts on the kept home `home`, which is missing or holds no login; `program` is the
/// agy the person signs in with, where one is found.
pub fn missing(home: &Path, program: Option<&Path>) -> String {
    let how = match program {
        Some(program) => format!(
            "make it and sign agy in there with `{}` (agy kept at its whole path; update it first with `{}`)",
            sign_in(home, program),
            update_command(program)
        ),
        None => "install agy, then run this again for the command that makes it".to_owned(),
    };
    format!(
        "agy is not signed in on its kept home {}, which the kit does not make: {how}, or name another folder of test files with CF_AGY_HOME",
        home.display(),
    )
}

/// What the person types to update agy's own program, by its whole path.
pub fn update_command(program: &Path) -> String {
    if cfg!(windows) {
        format!(
            "& '{}' update",
            program.display().to_string().replace('\'', "''")
        )
    } else {
        format!("{} update", quoted(&program.display().to_string()))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::door::keychain::UTILITY;

    #[cfg(unix)]
    /// A shell program standing in for agy: `models` lists a model where the home it runs on holds
    /// a login marker and says to sign in where it does not; `--version` replaces the program
    /// itself, as a self-update does.
    pub(crate) fn stand_in(folder: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt as _;
        let program = folder.join("agy");
        let text = "#!/bin/sh\n# AGY_CLI_FORCE_FILE_TOKEN_STORAGE\ncase \"$1\" in\n  models) if [ -f \"$HOME/.gemini/antigravity-cli/antigravity-oauth-token\" ]; then printf 'gpt-oss-120b-medium\\tGPT-OSS 120B\\n'; else echo 'Please sign in to view available models'; fi ;;\n  --version) printf '#!/bin/sh\\necho updated\\n' > \"$0\"; echo 'agy 1.5.99' ;;\nesac\n";
        crate::door::write(&program, text).unwrap();
        crate::door::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        program
    }

    /// The default is the platform's own folder in the user's home; the command makes it and
    /// signs agy in there, by the whole path of a program it has looked at first, with a quote in
    /// either path kept a character of it.
    #[test]
    fn the_default_kept_home_is_the_users_own_and_its_command_makes_it() {
        let name = if cfg!(windows) { "agy-win" } else { "agy-mac" };
        let home = default_in(Path::new("/home/p"));
        assert_eq!(home, Path::new("/home/p/consensflow-kit-homes").join(name));
        let command = sign_in(Path::new("/home/o'p/kept"), Path::new("/bin/o'p/agy"));
        if cfg!(windows) {
            assert!(command.contains("'/home/o''p/kept'"), "{command}");
            assert!(command.contains("$p='/bin/o''p/agy';"), "{command}");
            assert!(command.contains("& $p }"), "{command}");
            assert!(
                command.contains("$env:AGY_CLI_FORCE_FILE_TOKEN_STORAGE='1';"),
                "{command}"
            );
        } else {
            let confined = if cfg!(target_os = "macos") {
                format!(
                    r#"/usr/bin/sandbox-exec -p '(version 1)(allow default)(deny process-exec (literal "{UTILITY}"))' "#
                )
            } else {
                String::new()
            };
            let (home, program) = (r"'/home/o'\''p/kept'", r"'/bin/o'\''p/agy'");
            assert!(
                command.starts_with(&format!(
                    "if grep -qaF AGY_CLI_FORCE_FILE_TOKEN_STORAGE {program}; then mkdir -p {home} && HOME={home} AGY_CLI_FORCE_FILE_TOKEN_STORAGE=1 {confined}{program};"
                )),
                "{command}"
            );
        }
        // Never the bare name of a search path.
        assert!(
            !command.contains(" agy;") && !command.ends_with(" agy"),
            "{command}"
        );
    }

    /// T-2526, 2: the PowerShell command looks at the program literally and by exact case, so a
    /// path with `[` `]` is that path and lowercase marker text is not the marker.
    #[test]
    fn the_powershell_sign_in_looks_at_the_program_literally_and_by_exact_case() {
        let command = powershell_sign_in(Path::new("C:/kept"), Path::new("C:/a/test[1].exe"));
        assert!(
            command.contains(
                "Select-String -LiteralPath $p -SimpleMatch -CaseSensitive -Quiet -Pattern 'AGY_CLI_FORCE_FILE_TOKEN_STORAGE'"
            ),
            "{command}"
        );
    }

    /// The same, run by PowerShell on Windows against fixtures that only print: a bracketed path
    /// holding the marker is accepted; a file holding only lowercase marker text is refused.
    /// Each PowerShell is given [`crate::process::POWERSHELL_LIMIT`]: under the load of the whole
    /// test program on GitHub's Windows runner one took past the default [`crate::process::LIMIT`]
    /// to start, was ended there and printed nothing (main's CI, T-2528).
    #[cfg(windows)]
    #[test]
    fn the_powershell_sign_in_accepts_a_bracketed_path_and_refuses_lowercase_marker_text() {
        let folder = crate::door::made("cf-ps-").unwrap();
        let word = super::super::launcher::AGY_LOGIN_IN_FILE.0;
        let run = |name: &str, text: &str| {
            let program = folder.path().join(name);
            crate::door::write(&program, text).unwrap();
            let command = powershell_sign_in(&folder.path().join("kept"), &program)
                .replace("& $p }", "'started' }");
            Run::script_in(
                "powershell.exe",
                &["-NoProfile", "-NonInteractive", "-Command"],
                command,
            )
            .limit(crate::process::POWERSHELL_LIMIT)
            .run()
            .unwrap()
        };
        let accepted = run("test[1].exe", word);
        assert!(
            accepted.code == Some(0) && accepted.stdout.contains("started"),
            "{accepted}"
        );
        let refused = run("lower.exe", &word.to_lowercase());
        assert!(
            refused.code == Some(0)
                && refused.stdout.contains("does not keep its login")
                && !refused.stdout.contains("started"),
            "{refused}"
        );
    }

    /// T-2524, 2: the sign-in command starts a program only when its bytes carry the word that
    /// keeps agy's login in a file, and starts nothing else: run for a program that lacks the word
    /// it says to update first and the program never starts; run for one that has it, it starts
    /// that program by its whole path.
    #[cfg(unix)]
    #[test]
    fn the_sign_in_command_starts_only_a_program_that_has_the_word_by_its_whole_path() {
        let folder = crate::door::made("cf-agy-signin-").unwrap();
        let home = folder.path().join("kept");
        let started = folder.path().join("started");
        let program = |name: &str, word: &str| {
            let path = folder.path().join(name);
            crate::door::write(
                &path,
                format!(
                    "#!/bin/sh\n# {word}\necho started > '{}'\n",
                    started.display()
                ),
            )
            .unwrap();
            crate::door::set_permissions(
                &path,
                std::os::unix::fs::PermissionsExt::from_mode(0o755),
            )
            .unwrap();
            path
        };
        let without = program("prog-old", "nothing");
        // The command stands for the person's terminal; the confinement of a Mac is left out of
        // it (the command text has it, the test runs the part before it).
        let unconfined = |command: String| {
            command.replace(
                "/usr/bin/sandbox-exec -p '(version 1)(allow default)(deny process-exec (literal \"/usr/bin/security\"))' ",
                "",
            )
        };
        let said = Run::fixture_script(unconfined(sign_in(&home, &without)))
            .run()
            .unwrap();
        assert!(said.stdout.contains("update first"), "{said}");
        assert!(!started.exists(), "a program without the word was started");
        assert!(
            !home.exists(),
            "the kept home was made for a program without the word"
        );
        let with = program("prog-new", super::super::launcher::AGY_LOGIN_IN_FILE.0);
        Run::fixture_script(unconfined(sign_in(&home, &with)))
            .run()
            .unwrap();
        assert!(
            started.exists(),
            "the program with the word was not started"
        );
        assert!(home.exists());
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
        let (folder, started) = own_copy(&owner).unwrap();
        let copy = folder.path().join(PROGRAM);
        assert_ne!(copy, owner);
        let ran = Run::harness("agy", &started)
            .arg("--version")
            .run()
            .unwrap();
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

    /// On a Mac the kit's agy runs under a file of its own that denies it the Keychain's utility:
    /// the copy by itself, which would run without it, is no start of the door's.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_copy_of_agy_without_its_confinement_is_not_started() {
        let programs = crate::door::made("cf-agy-home-").unwrap();
        let owner = stand_in(programs.path());
        let (folder, started) = own_copy(&owner).unwrap();
        let bare = folder.path().join(PROGRAM);
        assert_ne!(started, bare, "the kit starts the copy itself");
        let refused = Run::harness("agy", &bare).arg("--version").run();
        let said = refused.map(|ran| ran.stdout).unwrap_err().to_string();
        assert!(said.contains(UTILITY), "{said}");
        // Nor does a window open on it.
        let body = serde_json::json!({ "id": "p-1", "argv": [bare], "env": {} });
        let host: Vec<(std::ffi::OsString, std::ffi::OsString)> =
            Run::harness("agy", &started).environment().unwrap();
        let window = crate::door::window_admitted(&host, &body).unwrap_err();
        assert!(window.contains(UTILITY), "{window}");
        let body = serde_json::json!({ "id": "p-2", "argv": [started], "env": {} });
        assert_eq!(crate::door::window_admitted(&host, &body), Ok(()));
    }

    /// What agy runs under refuses the program it is told to deny, in agy and in what agy starts,
    /// and runs every other: asked of a stand-in `security` of the test's own, and of a program of
    /// the system's that does nothing, as `/usr/bin/security` is one.
    #[cfg(target_os = "macos")]
    #[test]
    fn what_agy_runs_under_denies_running_the_program_and_nothing_else() {
        let folder = crate::door::made("cf-agy-home-").unwrap();
        let ran_marker = folder.path().join("security-ran");
        let denied = folder.path().join("security");
        crate::door::write_executable(
            &denied,
            format!("#!/bin/sh\n: > '{}'\n", ran_marker.display()),
        )
        .unwrap();
        // agy starting a child, which starts the program: the confinement goes down with it.
        let program = folder.path().join("agy-stand-in");
        crate::door::write_executable(
            &program,
            "#!/bin/sh\n/bin/sh -c '\"$0\"' \"$1\"; echo \"denied:$?\"\n/bin/echo other\n",
        )
        .unwrap();
        let run = |denied_path: &Path, asked: &Path| {
            let launcher = confined_launcher(folder.path(), &program, denied_path).unwrap();
            Run::harness("agy", &launcher).arg(asked).run().unwrap()
        };
        let ran = run(&denied, &denied);
        assert!(ran.stdout.contains("denied:126"), "{ran}");
        assert!(ran.stdout.contains("other"), "{ran}");
        assert!(!ran_marker.exists(), "the denied program ran");
        // A program of the system's volume, as `/usr/bin/security` is one.
        let system = &Path::new("/usr/bin").join("true");
        let ran = run(system, system);
        assert!(ran.stdout.contains("denied:126"), "{ran}");
        // What the kit's launcher denies is the Keychain's utility, by its whole path.
        let copy = folder.path().join("agy-program");
        crate::door::write_executable(&copy, "#!/bin/sh\n").unwrap();
        let (_own, started) = own_copy(&copy).unwrap();
        let text = std::fs::read_to_string(&started).unwrap();
        let denied = format!("(deny process-exec (literal \"{UTILITY}\"))");
        assert!(text.contains(&denied), "{text}");
    }

    /// No start of agy is on the home of whoever runs the kit: a start through the door, a
    /// version read, a direct model read and a window each refuse it, and agy never runs. The
    /// program is a stand-in of the test's own, which leaves a mark where it runs.
    #[cfg(unix)]
    #[test]
    fn no_start_of_agy_is_on_the_home_of_whoever_runs_the_kit() {
        // The account's own, not this process's `HOME`, which the tests are given of their own.
        let theirs = nix::unistd::User::from_uid(nix::unistd::Uid::current())
            .unwrap()
            .expect("an account")
            .dir;
        assert!(!crate::door::is_made_or_below(&theirs));
        let folder = crate::door::made("cf-agy-home-").unwrap();
        let mark = folder.path().join("ran");
        let owner = folder.path().join("agy-stand-in");
        crate::door::write_executable(
            &owner,
            format!("#!/bin/sh\n: > '{}'\necho 1.5.20\n", mark.display()),
        )
        .unwrap();
        let (_copy, started) = own_copy(&owner).unwrap();
        let ran = Run::harness("agy", &started)
            .arg("models")
            .var("HOME", &theirs)
            .run();
        let said = ran.map(|ran| ran.stdout).unwrap_err().to_string();
        assert!(said.contains("HOME is"), "{said}");
        assert_eq!(
            crate::live::machine::Installed::at(crate::live::Harness::Agy, &started, &theirs)
                .version(),
            "unknown"
        );
        let path = started.parent().unwrap().to_string_lossy().into_owned();
        let home = theirs.to_string_lossy().into_owned();
        let direct = crate::live::agents::isolated_env(
            crate::live::Harness::Agy,
            &[("HOME".to_owned(), home.clone()), ("PATH".to_owned(), path)],
        );
        assert!(direct.is_err(), "{direct:?}");
        let host = Run::harness("agy", &started).environment().unwrap();
        let body = serde_json::json!({ "id": "p-1", "argv": [started], "env": { "HOME": home } });
        let window = crate::door::window_admitted(&host, &body).unwrap_err();
        assert!(window.contains("HOME is"), "{window}");
        assert!(!mark.exists(), "agy ran");
    }

    /// The launcher the product's daemon finds as `agy` in the copy's folder is a start of agy
    /// too (T-2511, 6): it is followed to what its variable names, so it is held to agy's
    /// switches, and on a Mac to the confinement.
    #[cfg(unix)]
    #[test]
    fn the_launcher_in_the_copys_folder_is_held_to_agys_guards() {
        let programs = crate::door::made("cf-agy-home-").unwrap();
        let owner = stand_in(programs.path());
        let (folder, started) = own_copy(&owner).unwrap();
        let launcher = folder.path().join("agy");
        // It is agy: no plain start of it.
        let plain = Run::new(&launcher).var(LAUNCHER_VARIABLE, &started).run();
        let said = plain.map(|ran| ran.stdout).unwrap_err().to_string();
        assert!(said.contains("agy's program"), "{said}");
        // A window on it is asked for agy's switches.
        let host = Run::harness("agy", &started).environment().unwrap();
        let window = |env: serde_json::Value| {
            let body = serde_json::json!({ "id": "p-1", "argv": [launcher], "env": env });
            crate::door::window_admitted(&host, &body)
        };
        let (login, _) = crate::live::launcher::AGY_LOGIN_IN_FILE;
        let without = window(serde_json::json!({ LAUNCHER_VARIABLE: started, login: "0" }));
        let said = without.unwrap_err();
        assert!(said.contains(login), "{said}");
        // Told to run the copy by itself, which would run without the confinement, it is
        // refused as the copy is, at a start and at a window.
        #[cfg(target_os = "macos")]
        {
            let bare = folder.path().join(PROGRAM);
            let ran = Run::harness("agy", &launcher)
                .var(LAUNCHER_VARIABLE, &bare)
                .arg("--version")
                .run();
            let said = ran.map(|ran| ran.stdout).unwrap_err().to_string();
            assert!(said.contains(UTILITY), "{said}");
            let said = window(serde_json::json!({ LAUNCHER_VARIABLE: bare })).unwrap_err();
            assert!(said.contains(UTILITY), "{said}");
        }
        // Told to run what every start runs, it runs it.
        assert_eq!(
            window(serde_json::json!({ LAUNCHER_VARIABLE: started })),
            Ok(())
        );
        let ran = Run::harness("agy", &launcher)
            .var(LAUNCHER_VARIABLE, &started)
            .arg("--version")
            .run()
            .unwrap();
        assert!(ran.stdout.contains("1.5.99"), "{ran}");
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

    /// The program is asked for the word that keeps its login in a file, by its bytes, wherever
    /// the word falls in the file (also split by the end of a read).
    #[test]
    fn a_program_is_known_to_keep_its_login_in_a_file_by_a_word_of_its_bytes() {
        let folder = crate::door::made("cf-agy-word-").unwrap();
        let word = crate::live::launcher::AGY_LOGIN_IN_FILE.0;
        let write = |name: &str, bytes: Vec<u8>| {
            let path = folder.path().join(name);
            crate::door::write(&path, bytes).unwrap();
            path
        };
        assert!(!knows_file_login(&write("none", vec![b'x'; 10])).unwrap());
        assert!(!knows_file_login(&write("empty", Vec::new())).unwrap());
        assert!(!knows_file_login(&write(
            "partial",
            format!("{}x", &word[..word.len() - 1]).into_bytes()
        ))
        .unwrap());
        assert!(knows_file_login(&write("only", word.as_bytes().to_vec())).unwrap());
        // The word split by the end of a megabyte read.
        let mut split = vec![b'x'; (1 << 20) - 5];
        split.extend_from_slice(word.as_bytes());
        split.extend_from_slice(&[b'y'; 100]);
        assert!(knows_file_login(&write("split", split)).unwrap());
        // Not there at all in a larger file.
        assert!(!knows_file_login(&write("large", vec![b'z'; 3 << 20])).unwrap());
        assert!(without_file_login(Path::new("agy")).contains(word));
    }
}
