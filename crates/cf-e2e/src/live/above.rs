//! What lies above a folder a live window opens in, which a harness may read.
//!
//! Pi's resource loader walks up from the folder it is started in: it reads the `AGENTS.md` or
//! `CLAUDE.md` of every folder above (Pi 1.6.0, `loadProjectContextFiles`, to the root), and the
//! `.agents/skills` of every folder above, to the repository's root or the file system's, where the
//! project is trusted; it puts their words, names and paths into the system prompt a live run
//! sends to a real model. The project folders of a live case are made below the person's home
//! (`~/.consensflow-candidate/live`), so for a Pi window that is the person's own `~/.agents/skills`
//! and `~/AGENTS.md`. A Pi run's project folders are made below the run's own home instead
//! ([`super::isolation::Isolation`]), and this says, before a window opens, whether anything
//! above that place holds a thing the harnesses read from above.
//!
//! The probe goes through the door's plain readers: a place inside a store of the account's is
//! never read by it, and is said to be held (it is the person's, and above the run's folder).

use std::io;
use std::path::{Path, PathBuf};

use crate::{Error, Result};

/// What Pi's published loader reads from a folder above the one it runs in, as its source says on
/// 1.6.0 and 1.6.1 (the two are the same in these files; `tests/pi-above/above.mjs` reads the
/// installed loader's own list and fails when this one is short of it):
///
/// - context files: `AGENTS.override.md`, `AGENTS.md`, `AGENTS.MD`, `CLAUDE.md`, `CLAUDE.MD` in
///   every folder to the file system's root (`core/resource-loader.js`, `loadContextFileFromDir`
///   and `loadProjectContextFiles`);
/// - skills: `.agents/skills` in every folder to the repository's root or the file system's
///   (`core/package-manager.js`, `collectAncestorAgentsSkillDirs`; `core/trust-manager.js`,
///   `hasTrustRequiringProjectResources`), and the project's own `.pi` folder;
/// - Git metadata: a `.git` entry in every folder above (`findGitRepoRoot` in the same files;
///   `core/resource-loader.js`, `findShadowedContextFile`; `core/footer-data-provider.js`,
///   `findGitPaths`, which reads a worktree's `.git` file and its `commondir`).
///
/// The other harnesses' names ride along: what a harness reads from above its folder is nothing a
/// live run should leave to chance.
pub(crate) const NAMES: [&str; 14] = [
    "AGENTS.override.md",
    "AGENTS.md",
    "AGENTS.MD",
    "CLAUDE.md",
    "CLAUDE.MD",
    "CLAUDE.local.md",
    ".agents",
    ".pi",
    ".claude",
    ".codex",
    ".devin",
    ".muse",
    ".git",
    ".cognition",
];

/// One thing found above a folder: where, and why it is not read as an absence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    /// The folder above that holds it.
    pub folder: PathBuf,
    /// Its name.
    pub name: &'static str,
}

impl std::fmt::Display for Held {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "{} in {}", self.name, self.folder.display())
    }
}

/// Whether `place` is there (a link as itself): a definite absence is `false`; a place of a store
/// of the account's, which the door's readers do not read, or one the system will not let be
/// looked at, is the person's and is there; any other failure is the error, so that the folder
/// is refused (a check that could not be made is never a clear one).
fn there(place: &Path) -> io::Result<bool> {
    match crate::door::reads::symlink_metadata(place) {
        Ok(_) => Ok(true),
        Err(failed) => match failed.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Ok(false),
            io::ErrorKind::PermissionDenied => Ok(true),
            _ => Err(failed),
        },
    }
}

/// The folders from `start` upward, `start` first, as it is spelled and as it resolves.
fn upward(
    start: &Path,
    canonical: &dyn Fn(&Path) -> io::Result<PathBuf>,
) -> std::result::Result<Vec<PathBuf>, String> {
    let real = canonical(start)
        .map_err(|failed| format!("{} cannot be resolved ({failed})", start.display()))?;
    let mut folders: Vec<PathBuf> = Vec::new();
    for from in [start.to_path_buf(), real] {
        for folder in from.ancestors() {
            if !folders.iter().any(|held| held == folder) {
                folders.push(folder.to_path_buf());
            }
        }
    }
    Ok(folders)
}

/// What `start` and every folder above it holds of what Pi and the other harnesses read from
/// above, asked of `look`; or why it could not be told, naming the folder.
pub(crate) fn held_with(
    start: &Path,
    canonical: &dyn Fn(&Path) -> io::Result<PathBuf>,
    look: &dyn Fn(&Path) -> io::Result<bool>,
) -> std::result::Result<Vec<Held>, String> {
    let mut held = Vec::new();
    for folder in upward(start, canonical)? {
        for name in NAMES {
            let place = folder.join(name);
            let found = look(&place).map_err(|failed| {
                format!(
                    "{} could not be looked at, above {} ({failed})",
                    place.display(),
                    start.display()
                )
            })?;
            if found {
                held.push(Held {
                    folder: folder.clone(),
                    name,
                });
            }
        }
    }
    Ok(held)
}

/// [`held_with`] through the door's readers.
pub fn held_above(start: &Path) -> std::result::Result<Vec<Held>, String> {
    held_with(
        start,
        &|folder: &Path| crate::door::reads::canonicalize(folder),
        &|place: &Path| there(place),
    )
}

/// `start` itself, where nothing in it or above it is read from above: or why not, in words that
/// say what is there and what to do (never what a file holds). A lookup that could not be made
/// is a refusal too, naming the folder.
pub fn refuse_if_held(start: &Path) -> Result {
    refuse_by(start, held_above(start))
}

/// The folder a window opens in, `cwd`: nothing above it (its own folder is the kit's, with the
/// brief and the repository it made).
pub fn refuse_if_held_above(cwd: &Path) -> Result {
    match cwd.parent() {
        Some(above) => refuse_by(cwd, held_above(above)),
        None => Err(Error::Daemon(format!(
            "the folder {} has no folder above it to look at",
            cwd.display()
        ))),
    }
}

fn refuse_by(start: &Path, found: std::result::Result<Vec<Held>, String>) -> Result {
    let held = match found {
        Ok(held) if held.is_empty() => return Ok(()),
        Ok(held) => held,
        Err(why) => {
            return Err(Error::Daemon(format!(
                "what lies above the folder a Pi window opens in, {}, could not be checked: {why}. \
                 Pi takes the context files and the `.agents/skills` of every folder above its own",
                start.display()
            )))
        }
    };
    let shown: Vec<String> = held.iter().take(6).map(ToString::to_string).collect();
    let more = held.len().saturating_sub(shown.len());
    Err(Error::Daemon(format!(
        "the folder the run's Pi windows open in, {}, has things above it that Pi reads and sends \
         to its model: {}{}. Pi takes the context files and the `.agents/skills` of every folder \
         above its own. Set TMPDIR (TEMP on Windows) to a folder with nothing of the kind above it",
        start.display(),
        shown.join("; "),
        if more == 0 {
            String::new()
        } else {
            format!(" and {more} more")
        }
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decoy() -> crate::door::Made {
        crate::door::made("t-above-").unwrap()
    }

    fn put(path: &Path, text: &str) {
        crate::door::make_dir(path.parent().unwrap()).unwrap();
        crate::door::write(path, text).unwrap();
    }

    #[test]
    fn a_skills_folder_above_the_run_folder_is_found_with_where_it_is() {
        let top = decoy();
        put(&top.path().join(".agents/skills/decoy/SKILL.md"), "decoy");
        let run = top.path().join("a/b/run");
        crate::door::make_dir(&run).unwrap();
        let held = held_above(&run).unwrap();
        assert!(
            held.iter().any(|found| found.name == ".agents"
                && crate::door::reads::canonicalize(&found.folder).unwrap()
                    == crate::door::reads::canonicalize(top.path()).unwrap()),
            "{held:?}"
        );
    }

    #[test]
    fn a_context_file_above_the_run_folder_is_found() {
        let top = decoy();
        put(&top.path().join("AGENTS.md"), "decoy");
        let run = top.path().join("a/run");
        crate::door::make_dir(&run).unwrap();
        assert!(held_above(&run).unwrap().iter().any(|found| found.name == "AGENTS.md"));
    }

    #[test]
    fn a_folder_with_nothing_above_it_that_is_read_is_clear() {
        let top = decoy();
        let run = top.path().join("a/b");
        crate::door::make_dir(&run).unwrap();
        // The folders above the made one (the machine's temp folder and up) are the machine's:
        // nothing the decoy made is held there.
        let held: Vec<_> = held_above(&run)
            .unwrap()
            .into_iter()
            .filter(|found| found.folder.starts_with(top.path()))
            .collect();
        assert_eq!(held, Vec::new());
    }

    #[test]
    fn the_refusal_names_what_is_above_and_what_to_do_and_none_of_what_it_holds() {
        let top = decoy();
        put(&top.path().join("CLAUDE.md"), "SECRET-WORDS-IN-A-FILE");
        let run = top.path().join("run");
        crate::door::make_dir(&run).unwrap();
        let said = refuse_if_held(&run).unwrap_err().to_string();
        assert!(said.contains("CLAUDE.md"), "{said}");
        assert!(said.contains("TMPDIR"), "{said}");
        assert!(!said.contains("SECRET-WORDS-IN-A-FILE"), "{said}");
    }

    fn never(_: &Path) -> io::Result<bool> {
        Err(io::Error::other("injected"))
    }

    fn absent(_: &Path) -> io::Result<bool> {
        Ok(false)
    }

    fn itself(path: &Path) -> io::Result<PathBuf> {
        Ok(path.to_path_buf())
    }

    #[test]
    fn a_lookup_that_cannot_be_made_is_a_refusal_naming_the_folder_never_a_clear() {
        let top = decoy();
        let run = top.path().join("run");
        crate::door::make_dir(&run).unwrap();
        let said = held_with(&run, &itself, &never).unwrap_err();
        assert!(said.contains("could not be looked at"), "{said}");
        assert!(said.contains(&run.to_string_lossy().into_owned()), "{said}");
        // Through the refusal the run is given.
        let refused = refuse_by(&run, Err(said)).unwrap_err().to_string();
        assert!(refused.contains("could not be checked"), "{refused}");
        // A definite absence is clear.
        assert_eq!(held_with(&run, &itself, &absent).unwrap(), Vec::new());
    }

    #[test]
    fn a_folder_that_cannot_be_resolved_is_a_refusal_naming_it() {
        let top = decoy();
        let run = top.path().join("run");
        let lost = |_: &Path| -> io::Result<PathBuf> { Err(io::Error::other("gone")) };
        let said = held_with(&run, &lost, &absent).unwrap_err();
        assert!(said.contains("cannot be resolved"), "{said}");
        assert!(said.contains(&run.to_string_lossy().into_owned()), "{said}");
    }

    #[test]
    fn git_metadata_above_the_run_folder_is_refused_as_the_loader_reads_it() {
        let top = decoy();
        crate::door::make_dir(&top.path().join(".git")).unwrap();
        let run = top.path().join("a/run");
        crate::door::make_dir(&run).unwrap();
        assert!(held_above(&run).unwrap().iter().any(|found| found.name == ".git"));
    }

    /// What Pi's loader reads is in `tests/pi-above/reads.json`, which the offline run checks
    /// against the installed loader's own list: every name there is a name this probe looks for.
    #[test]
    fn every_name_pis_loader_reads_from_above_is_one_the_probe_looks_for() {
        let reads: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/pi-above/reads.json")).unwrap();
        for (group, names) in reads.as_object().unwrap() {
            for name in names.as_array().unwrap() {
                let first = name.as_str().unwrap().split('/').next().unwrap();
                assert!(NAMES.contains(&first), "{group}: {first} is not looked for");
            }
        }
    }

    #[test]
    fn a_window_folders_own_files_are_not_above_it_and_what_is_above_it_is() {
        let top = decoy();
        let run = top.path().join("a/run");
        put(&run.join("AGENTS.md"), "the kit's brief");
        assert_eq!(refuse_if_held_above(&run).map_err(|failed| failed.to_string()), Ok(()));
        put(&top.path().join("a/CLAUDE.md"), "above");
        assert!(refuse_if_held_above(&run).is_err());
    }
}
