//! Where a program is on the `PATH` of this run, as a shell finds it: the first
//! folder that holds a file of its name (on Windows, of its name with one of
//! the extensions of `PATHEXT`), but for the folders that hold no harness of
//! the machine's own.

use std::io;
use std::path::{Path, PathBuf};

use crate::process::{own_var, Run};
use crate::{Error, Result};

/// Where the program `name` is, on the `PATH` of this run, as a shell finds it.
/// A machine that has none is an error that says so.
pub fn command(name: &str) -> Result<PathBuf> {
    #[cfg(all(test, unix))]
    if let Some(program) = fake::command(name) {
        return Ok(program);
    }
    if own_var("CF_E2E_STAND_IN").as_deref() == Some("1")
        && super::Harness::from_name(name).is_some()
    {
        return Err(Error::Program {
            action: "find",
            program: name.to_owned(),
            source: io::Error::other(format!(
                "stand-in {name} executable lookup cannot search the machine's PATH"
            )),
        });
    }
    let path = own_var("PATH").unwrap_or_default();
    find(name, &path, own_var("PATHEXT").as_deref()).ok_or_else(|| not_found(name))
}

// The parity setup test must exercise the real installed-for route without
// letting a stand-in search the machine's PATH. Its fake is local to the test
// thread and cannot name a program outside the stand-in's own files.
#[cfg(all(test, unix))]
pub(super) mod fake {
    use std::cell::RefCell;
    use std::path::PathBuf;

    thread_local! { static CLAUDE: RefCell<Option<PathBuf>> = const { RefCell::new(None) }; }

    pub(in super::super) struct Claude;

    impl Claude {
        pub(in super::super) fn new(program: PathBuf) -> Self {
            crate::standin_process::require_watch_path(&program, "fabricated Claude lookup");
            assert!(program.is_file(), "the fabricated Claude is missing");
            CLAUDE.with(|slot| {
                assert!(
                    slot.borrow().is_none(),
                    "a fabricated Claude is already active"
                );
                *slot.borrow_mut() = Some(program);
            });
            Self
        }
    }

    impl Drop for Claude {
        fn drop(&mut self) {
            CLAUDE.with(|slot| *slot.borrow_mut() = None);
        }
    }

    pub(super) fn command(name: &str) -> Option<PathBuf> {
        if name == "claude" {
            CLAUDE.with(|slot| slot.borrow().clone())
        } else {
            None
        }
    }
}

/// The error of a program `name` that is in no folder of the `PATH`.
fn not_found(name: &str) -> Error {
    Error::Program {
        action: "find",
        program: name.to_owned(),
        source: io::Error::new(
            io::ErrorKind::NotFound,
            "it is in no folder of the PATH of this run: install it, or put its folder on the PATH",
        ),
    }
}

/// Where the program `name` is on the `PATH` of this run, the first of its files there,
/// in the order a shell looks, that runs: asked `probe`, it ends 0. A file a shell finds
/// is not always a program: the Microsoft Store's app-execution alias of `python3`, on
/// the `PATH` of a Windows 11 user who has not turned it off, ends 9009 with "Python was
/// not found" whatever it is asked (zeewin, 2026-10-16), and may come before a Python
/// that runs; and a Python the Store installed is an alias of the same kind in the same
/// folder, so only running it tells the two apart. The `probe` is never empty: the alias
/// asked nothing opens the Store.
pub fn working_command(name: &str, probe: &[&str]) -> Result<PathBuf> {
    let path = own_var("PATH").unwrap_or_default();
    working(name, &path, own_var("PATHEXT").as_deref(), probe)
}

/// [`working_command`] on the `path` and the extensions it is given: each file of the
/// name is run in turn, and none that runs is an error that says how each ended.
pub(super) fn working(
    name: &str,
    path: &str,
    extensions: Option<&str>,
    probe: &[&str],
) -> Result<PathBuf> {
    let found = candidates(name, path, extensions, true);
    if found.is_empty() {
        return Err(not_found(name));
    }
    let mut failed = Vec::new();
    for candidate in found {
        match runs(candidate, name, probe) {
            Ok(program) => return Ok(program),
            Err(error) => failed.push(error.to_string()),
        }
    }
    Err(Error::Program {
        action: "run",
        program: name.to_owned(),
        source: io::Error::other(format!(
            "no file of the name on the PATH of this run runs: {}",
            failed.join("; ")
        )),
    })
}

/// `found`, the program `name`, if it ends 0 when it is asked `probe`; an error that
/// says how it ended otherwise.
pub(super) fn runs(found: PathBuf, name: &str, probe: &[&str]) -> Result<PathBuf> {
    // A harness's program is started as one: on the run's homes, with its update switches.
    let start = match super::Harness::from_name(name) {
        Some(harness) => Run::harness(harness.name(), &found),
        None => Run::new(&found),
    };
    let ran = start.args(probe).closed_input().run()?;
    if ran.code == Some(0) {
        return Ok(found);
    }
    Err(Error::Program {
        action: "run",
        program: name.to_owned(),
        source: io::Error::other(format!(
            "{} {} is no program that runs: {ran}",
            found.display(),
            probe.join(" ")
        )),
    })
}

/// [`find`] for a program the kit looks for outside the owner's Pi (`node`, `npm`): no folder of
/// `path`, and no file, that is or leads into one of `pi`'s places is looked at.
pub(crate) fn find_outside(
    command: &str,
    path: &str,
    extensions: Option<&str>,
    pi: &[PathBuf],
) -> Option<PathBuf> {
    candidates_outside(command, path, extensions, true, Some(pi))
        .into_iter()
        .next()
}

/// The places of the owner's Pi, as the table of stores has them for this process's account.
pub(crate) fn pi_places() -> Vec<PathBuf> {
    crate::door::source::places_of(crate::live::stores::Whose::Pi)
}

/// Whether `candidate` is, or leads into, one of `pi`'s places. Each part of it is looked at
/// from the top, a link read for where it leads, and nothing at or below one of the places is
/// looked at at all: the text decides. One that cannot be told is said to reach it.
pub(crate) fn reaches_pi(candidate: &Path, pi: &[PathBuf]) -> bool {
    use std::collections::VecDeque;
    use std::path::Component;
    // A place by the real name of the folder it is in as well (a Mac's `/var` is a link).
    let places: Vec<PathBuf> = pi
        .iter()
        .flat_map(|place| {
            let real = place
                .parent()
                .zip(place.file_name())
                .and_then(|(folder, name)| Some(std::fs::canonicalize(folder).ok()?.join(name)));
            std::iter::once(place.clone()).chain(real)
        })
        .collect();
    let parts = |path: &Path| -> VecDeque<std::ffi::OsString> {
        path.components()
            .map(|part| part.as_os_str().to_owned())
            .collect()
    };
    let mut left = parts(candidate);
    let mut at = PathBuf::new();
    let mut links = 0;
    while let Some(part) = left.pop_front() {
        match Path::new(&part).components().next() {
            Some(Component::CurDir) | None => continue,
            Some(Component::ParentDir) => {
                at.pop();
                continue;
            }
            _ => at.push(&part),
        }
        if places.iter().any(|place| at.starts_with(place)) {
            return true;
        }
        match std::fs::symlink_metadata(&at) {
            Ok(found) if found.file_type().is_symlink() => {
                links += 1;
                let Ok(target) = std::fs::read_link(&at) else {
                    return true;
                };
                if links > 40 {
                    return true;
                }
                at.pop();
                if target.is_absolute() {
                    at = PathBuf::new();
                }
                for part in parts(&target).into_iter().rev() {
                    left.push_front(part);
                }
            }
            Ok(_) => {}
            // What is not there leads nowhere: the rest of the text decides.
            Err(failed) if failed.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return true,
        }
    }
    false
}

/// [`command`] on the `path` and the extensions it is given.
pub(crate) fn find(command: &str, path: &str, extensions: Option<&str>) -> Option<PathBuf> {
    candidates(command, path, extensions, true)
        .into_iter()
        .next()
}

/// Muse's echo tests may inspect the inherited install launcher itself.
pub(crate) fn find_muse_install(path: &str) -> Option<PathBuf> {
    candidates("muse", path, Some(".CMD;.EXE"), false)
        .into_iter()
        .next()
}

/// Every file a shell would take for `command` on the `path`, in the order it looks: in
/// each folder, the first of the extensions it is given (on Windows) that names a file.
fn candidates(command: &str, path: &str, extensions: Option<&str>, check: bool) -> Vec<PathBuf> {
    // Node and npm are looked for outside the owner's Pi, whose files the kit does not look at.
    let pi = ["node", "npm"].contains(&command).then(pi_places);
    candidates_outside(command, path, extensions, check, pi.as_deref())
}

/// [`candidates`], none of them in or leading into one of `pi`'s places where those are given.
fn candidates_outside(
    command: &str,
    path: &str,
    extensions: Option<&str>,
    check: bool,
    pi: Option<&[PathBuf]>,
) -> Vec<PathBuf> {
    let suffixes: Vec<&str> = if cfg!(windows) {
        extensions
            .unwrap_or(".COM;.EXE;.BAT;.CMD")
            .split(';')
            .filter(|extension| !extension.is_empty())
            .collect()
    } else {
        vec![""]
    };
    std::env::split_paths(path)
        .filter(|folder| !folder.as_os_str().is_empty())
        // A search kept out of the owner's Pi takes no relative entry: what it leads to depends
        // on the folder the run is in, and could be anywhere.
        .filter(|folder| pi.is_none() || folder.is_absolute())
        .filter(|folder| !holds_no_harness(folder))
        .filter_map(|folder| {
            suffixes
                .iter()
                .map(|suffix| folder.join(format!("{command}{suffix}")))
                .find(|candidate| {
                    if pi.is_some_and(|pi| reaches_pi(candidate, pi)) {
                        return false;
                    }
                    if !check && !crate::standin_process::outside_inherited_harness_homes(candidate)
                    {
                        return false;
                    }
                    if check {
                        crate::standin_process::require_search_candidate(
                            candidate,
                            "harness search lookup",
                        );
                        if ["claude", "codex", "pi", "devin", "muse"].contains(&command)
                            && !crate::standin_process::may_search_harness(candidate)
                        {
                            return false;
                        }
                    }
                    candidate.is_file()
                })
        })
        .collect()
}

/// Whether a folder of the `PATH` holds a stand-in for a harness and not the
/// harness. A terminal app's shims come first on the `PATH` inside its panes
/// (cmux has its own `claude`) and start nothing outside it.
fn holds_no_harness(folder: &Path) -> bool {
    let names: Vec<String> = folder
        .components()
        .map(|part| part.as_os_str().to_string_lossy().to_ascii_lowercase())
        .collect();
    names
        .iter()
        .any(|name| name == "cmux-cli-shims" || name == "cmux.app")
}

#[cfg(test)]
mod tests {

    use super::*;

    /// The name a command's file has on this platform.
    fn file_of(command: &str) -> String {
        if cfg!(windows) {
            format!("{command}.cmd")
        } else {
            command.to_owned()
        }
    }

    fn path_of(folders: &[&Path]) -> String {
        std::env::join_paths(folders)
            .unwrap()
            .to_string_lossy()
            .into_owned()
    }

    /// T-2471 finding 5: the search for Node and npm looks at nothing that is, or leads into,
    /// the owner's Pi: a folder of the path inside it, and a link on the path to one.
    #[cfg(unix)]
    #[test]
    fn a_search_for_node_looks_at_nothing_inside_the_owners_pi() {
        let (home, other) = (
            crate::door::made("t-").unwrap(),
            crate::door::made("t-").unwrap(),
        );
        let pi = home.path().join(".pi");
        let bin = pi.join("agent/bin");
        crate::door::write(bin.join("node"), "the owner's").unwrap();
        let linked = home.path().join("tools");
        crate::door::symlink(&bin, &linked).unwrap();
        let pointing = other.path().join("node");
        crate::door::symlink(bin.join("node"), &pointing).unwrap();
        let roots = [pi.clone()];
        for folder in [bin.clone(), linked.clone(), other.path().to_path_buf()] {
            assert_eq!(
                find_outside("node", &path_of(&[&folder]), None, &roots),
                None,
                "{}",
                folder.display()
            );
        }
        // A folder named in the path but not there, inside the Pi home, is not looked at either.
        assert!(reaches_pi(&pi.join("absent/node"), &roots));
        // One outside it is found, whatever stands before it.
        crate::door::write(other.path().join("yes/node"), "a node").unwrap();
        assert_eq!(
            find_outside(
                "node",
                &path_of(&[&bin, &other.path().join("yes")]),
                None,
                &roots
            ),
            Some(other.path().join("yes/node"))
        );
    }

    #[test]
    fn a_command_is_the_first_file_of_its_name_on_the_path() {
        let (first, second, empty) = (
            crate::door::made("t-").unwrap(),
            crate::door::made("t-").unwrap(),
            crate::door::made("t-").unwrap(),
        );
        let name = file_of("codex");
        crate::door::write(second.path().join(&name), "second").unwrap();
        let path = path_of(&[empty.path(), first.path(), second.path()]);
        // (On Windows the extension is the one `PATHEXT` names, as it names it.)
        assert_eq!(
            find("codex", &path, Some(".cmd")),
            Some(second.path().join(&name))
        );
        // Another folder has one before it: that one is the command.
        crate::door::write(first.path().join(&name), "first").unwrap();
        assert_eq!(
            find("codex", &path, Some(".cmd")),
            Some(first.path().join(&name))
        );
    }

    #[test]
    fn a_folder_of_the_name_is_no_command_and_a_command_that_is_not_there_is_none() {
        let folder = crate::door::made("t-").unwrap();
        crate::door::make_dir(folder.path().join(file_of("codex"))).unwrap();
        let missing = folder.path().join("no-such-folder");
        let path = path_of(&[folder.path(), &missing]);
        assert_eq!(find("codex", &path, None), None);
        assert_eq!(find("claude", &path, None), None);
        assert_eq!(find("codex", "", None), None);
    }

    #[cfg(windows)]
    #[test]
    fn on_windows_a_command_is_the_file_with_an_extension_of_pathext_in_its_order() {
        let folder = crate::door::made("t-").unwrap();
        crate::door::write(folder.path().join("codex.cmd"), "").unwrap();
        crate::door::write(folder.path().join("codex.exe"), "").unwrap();
        crate::door::write(folder.path().join("codex"), "").unwrap();
        let path = path_of(&[folder.path()]);
        assert_eq!(
            find("codex", &path, Some(".CMD;.EXE")),
            Some(folder.path().join("codex.CMD"))
        );
        assert_eq!(
            find("codex", &path, Some(".EXE;.CMD")),
            Some(folder.path().join("codex.EXE"))
        );
        assert_eq!(find("codex", &path, Some(".BAT")), None, "no bare name");
    }

    #[test]
    fn a_terminal_apps_shims_are_no_harness_of_the_machine() {
        let root = crate::door::made("t-").unwrap();
        let name = file_of("claude");
        let (cmux, app, real) = (
            root.path().join("cmux-cli-shims"),
            root.path().join("cmux.app").join("Contents").join("bin"),
            root.path().join("real"),
        );
        for folder in [&cmux, &app, &real] {
            crate::door::make_dir(folder).unwrap();
            crate::door::write(folder.join(&name), "").unwrap();
        }
        // Each is first on the path, and none of them is the command.
        let path = path_of(&[&cmux, &app, &real]);
        assert_eq!(find("claude", &path, Some(".cmd")), Some(real.join(&name)));
        // Without a real one there is none: a shim is not taken for a harness.
        let only = path_of(&[&cmux, &app]);
        assert_eq!(find("claude", &only, Some(".cmd")), None);
        // A folder of another name that ends in `bin` is as good as any.
        assert!(!holds_no_harness(&root.path().join("tools").join("bin")));
    }

    /// A program of the name `command` in `folder` that says `said` and ends `code`: a
    /// script on Unix, a batch file on Windows (where a status is not cut to a byte).
    fn program(folder: &Path, command: &str, said: &str, code: u32) -> PathBuf {
        let path = folder.join(file_of(command));
        let text = if cfg!(windows) {
            format!("@echo {said}\r\n@exit /b {code}\r\n")
        } else {
            format!("#!/bin/sh\necho '{said}'\nexit {code}\n")
        };
        crate::files::write_executable(&path, text).unwrap();
        path
    }

    #[test]
    fn a_file_of_the_name_that_does_not_run_is_passed_over_for_a_later_one_that_does() {
        // The Store's alias of `python3`, as zeewin has it first on its PATH: a shell finds
        // it, and whatever it is asked it ends 9009 and says there is no Python.
        let (alias, real) = (
            crate::door::made("t-").unwrap(),
            crate::door::made("t-").unwrap(),
        );
        let stub = program(
            alias.path(),
            "python3",
            "Python was not found; run without arguments to install from the Microsoft Store",
            9009,
        );
        let path = path_of(&[alias.path(), real.path()]);
        assert_eq!(find("python3", &path, Some(".cmd")), Some(stub.clone()));
        // Alone on the PATH it is no Python, and the error says how it ended.
        let refused = working("python3", &path, Some(".cmd"), &["--version"]).unwrap_err();
        let said = refused.to_string();
        assert!(
            matches!(&refused, Error::Program { action: "run", program, .. } if program == "python3"),
            "{said}"
        );
        assert!(said.contains("no file of the name on the PATH"), "{said}");
        assert!(
            said.contains(&format!(
                "{} --version is no program that runs",
                stub.display()
            )),
            "{said}"
        );
        assert!(said.contains("Python was not found"), "{said}");
        // A Python that runs, after it on the PATH, is the one taken.
        let python = program(real.path(), "python3", "Python 3.12.1", 0);
        assert_eq!(
            working("python3", &path, Some(".cmd"), &["--version"]).unwrap(),
            python
        );
        // And one first on the PATH is taken without the alias being asked.
        let first = path_of(&[real.path(), alias.path()]);
        assert_eq!(
            working("python3", &first, Some(".cmd"), &["--version"]).unwrap(),
            python
        );
        // None of the name at all is the error that it is in no folder of the PATH.
        let empty = crate::door::made("t-").unwrap();
        let none = working(
            "python3",
            &path_of(&[empty.path()]),
            Some(".cmd"),
            &["--version"],
        );
        assert!(
            matches!(&none, Err(Error::Program { action: "find", .. })),
            "{none:?}"
        );
    }

    #[test]
    fn a_program_that_is_on_no_folder_of_the_path_is_an_error_that_names_it() {
        let failed = command("no-such-program-for-the-live-tests").unwrap_err();
        assert!(
            matches!(&failed, Error::Program { action: "find", program, .. }
                if program == "no-such-program-for-the-live-tests"),
            "{failed}"
        );
        assert!(
            failed.to_string().starts_with(
                "could not find `no-such-program-for-the-live-tests`: it is in no folder"
            ),
            "{failed}"
        );
    }

    /// A folder as the path from this process's folder leads to it, for a search path.
    #[cfg(unix)]
    fn relative_to_here(folder: &Path) -> PathBuf {
        let here = std::env::current_dir().unwrap();
        let up: PathBuf = here.components().skip(1).map(|_| "..").collect();
        up.join(folder.strip_prefix("/").unwrap())
    }

    /// T-2473: a relative entry of the path is skipped by the search for Node and npm, never
    /// resolved against the folder the run is in, where it could lead into the owner's Pi.
    #[cfg(unix)]
    #[test]
    fn a_search_for_node_skips_a_relative_entry_of_the_path() {
        let home = crate::door::made("t-").unwrap();
        let bin = home.path().join("bin");
        crate::door::write(bin.join("node"), "a node").unwrap();
        let relative = relative_to_here(&bin);
        assert!(relative.join("node").is_file(), "{}", relative.display());
        let path = path_of(&[&relative]);
        assert_eq!(find_outside("node", &path, None, &[]), None);
        assert_eq!(
            find_outside("node", &path_of(&[&relative, &bin]), None, &[]),
            Some(bin.join("node"))
        );
    }
}
