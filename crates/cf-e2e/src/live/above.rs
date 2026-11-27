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

use std::path::{Path, PathBuf};

use crate::{Error, Result};

/// What a harness reads from a folder above the one it runs in: context files (`AGENTS.md`,
/// `CLAUDE.md`) and the folders of project resources (`.agents`, `.pi`, `.claude`, `.codex`,
/// `.devin`).
const NAMES: [&str; 12] = [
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

/// Whether `place` is there (a link as itself), or is a place of a store of the account's,
/// which the door's readers do not read and which is the person's, so there for this purpose.
fn there(place: &Path) -> bool {
    match crate::door::reads::symlink_metadata(place) {
        Ok(_) => true,
        Err(failed) => failed.kind() == std::io::ErrorKind::PermissionDenied,
    }
}

/// The folders from `start` upward, `start` first, as it is spelled and as it resolves.
fn upward(start: &Path) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = Vec::new();
    let real = crate::door::reads::canonicalize(start).ok();
    for from in std::iter::once(start.to_path_buf()).chain(real) {
        for folder in from.ancestors() {
            if !folders.iter().any(|held| held == folder) {
                folders.push(folder.to_path_buf());
            }
        }
    }
    folders
}

/// What `start` and every folder above it holds of what a harness reads from above.
pub fn held_above(start: &Path) -> Vec<Held> {
    upward(start)
        .into_iter()
        .flat_map(|folder| {
            NAMES.iter().copied().filter_map(move |name| {
                there(&folder.join(name)).then(|| Held {
                    folder: folder.clone(),
                    name,
                })
            })
        })
        .collect()
}

/// `start` itself, where nothing in it or above it is read from above: or why not, in words that
/// say what is there and what to do (never what a file holds).
pub fn refuse_if_held(start: &Path) -> Result {
    let held = held_above(start);
    if held.is_empty() {
        return Ok(());
    }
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
        let held = held_above(&run);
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
        assert!(held_above(&run).iter().any(|found| found.name == "AGENTS.md"));
    }

    #[test]
    fn a_folder_with_nothing_above_it_that_is_read_is_clear() {
        let top = decoy();
        let run = top.path().join("a/b");
        crate::door::make_dir(&run).unwrap();
        // The folders above the made one (the machine's temp folder and up) are the machine's:
        // nothing the decoy made is held there.
        let held: Vec<_> = held_above(&run)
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
}
