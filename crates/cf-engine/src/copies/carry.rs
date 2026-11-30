//! What a fresh checkout lacks, carried into a copy, copied and never linked (D1a decisions 18
//! and 19): one fixed list of the harnesses' project files, each where it is in the project's
//! folder and git does not track it, and the paths `.worktreeinclude` names where git ignores
//! them. What is there in the copy is never overwritten. The row lists each carried file, with
//! its hash where git does not ignore it; a folder git ignores is one line.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use cf_ledger::Carried;
use sha2::{Digest, Sha256};

use super::{CopyFailure, Failed};
use crate::git::{self, Git};
use crate::seams::CopyHost;

/// The harnesses' project files, which every copy is given whatever its harness.
const HARNESS_FILES: [&str; 9] = [
    ".claude/settings.local.json",
    ".mcp.json",
    ".pi",
    ".codex",
    ".agents",
    ".devin",
    ".cognition",
    "AGENTS.md",
    "CLAUDE.md",
];

/// What names further paths to carry, in git's ignore patterns.
const INCLUDE: &str = ".worktreeinclude";

/// The most paths given git in one command line.
const MOST_AT_ONCE: usize = 100;

/// How deep a folder is copied: far past any tree a project holds, and the end of a chain of
/// links that leads back into itself.
const MOST_DEEP: u32 = 64;

/// What is to be carried: a path of the project's folder, in `/`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Item {
    /// A file or a link, and whether git ignores it.
    File { path: String, ignored: bool },
    /// A folder git ignores, whole.
    Folder { path: String },
}

impl Item {
    fn path(&self) -> &str {
        match self {
            Item::File { path, .. } | Item::Folder { path } => path,
        }
    }
}

/// `job`, done off the engine's thread ([`CopyHost::off_thread`]): its answer, or why it gave
/// none.
pub(super) async fn apart<T: Send + 'static>(
    host: &dyn CopyHost,
    job: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> Result<T, String> {
    let answer = Arc::new(Mutex::new(None));
    let given = Arc::clone(&answer);
    host.off_thread(Box::new(move || {
        let made = job();
        if let Ok(mut given) = given.lock() {
            *given = Some(made);
        }
    }))
    .await?;
    let made = answer.lock().ok().and_then(|mut answer| answer.take());
    match made {
        Some(made) => made.map_err(|cause| cause.to_string()),
        None => Err("the work gave no answer".to_owned()),
    }
}

fn cannot(said: impl Into<String>) -> Failed {
    Failed::new(CopyFailure::Carry, said)
}

fn unread(git::Failed(said): git::Failed) -> Failed {
    cannot(said)
}

/// Carries what a checkout lacks from the project's folder `main` into the copy's `copy`:
/// what was carried, for the row.
pub(super) async fn carry(
    git: Git<'_>,
    host: &dyn CopyHost,
    main: &Path,
    copy: &Path,
) -> Result<Vec<Carried>, Failed> {
    let mut items = harness_files(git, host, main).await?;
    items.extend(included(git, main).await?);
    let items = once_each(items);
    let (main, copy) = (main.to_path_buf(), copy.to_path_buf());
    apart(host, move || copy_in(&main, &copy, &items))
        .await
        .map_err(cannot)
}

/// The harnesses' project files that are there and git does not track.
async fn harness_files(
    git: Git<'_>,
    host: &dyn CopyHost,
    main: &Path,
) -> Result<Vec<Item>, Failed> {
    let mut items = Vec::new();
    for name in HARNESS_FILES {
        let at = main.join(name);
        let Ok(found) = at.symlink_metadata() else {
            continue;
        };
        let tracked = git
            .names(main, &["--literal-pathspecs", "ls-files", "-z", "--", name])
            .await
            .map_err(unread)?;
        if found.is_dir() {
            if tracked.is_empty() && ignored(git, main, name).await? {
                items.push(Item::Folder {
                    path: name.to_owned(),
                });
                continue;
            }
            let (above, folder) = (main.to_path_buf(), name.to_owned());
            let files = apart(host, move || files_under(&above, &folder))
                .await
                .map_err(cannot)?;
            let untracked: Vec<String> = files
                .into_iter()
                .filter(|file| !tracked.contains(file))
                .collect();
            let those = ignored_among(git, main, &untracked).await?;
            items.extend(untracked.into_iter().map(|path| Item::File {
                ignored: those.contains(&path),
                path,
            }));
        } else if tracked.is_empty() {
            items.push(Item::File {
                ignored: ignored(git, main, name).await?,
                path: name.to_owned(),
            });
        }
    }
    Ok(items)
}

/// The paths `.worktreeinclude` names that git ignores.
async fn included(git: Git<'_>, main: &Path) -> Result<Vec<Item>, Failed> {
    if main.join(INCLUDE).symlink_metadata().is_err() {
        return Ok(Vec::new());
    }
    let from = format!("--exclude-from={INCLUDE}");
    let matching = ["ls-files", "-z", "--others", "--ignored", &from];
    let named = git
        .names(main, &[&matching[..], &["--directory"]].concat())
        .await
        .map_err(unread)?;
    let mut items = Vec::new();
    for entry in named {
        let Some(folder) = entry.strip_suffix('/') else {
            if ignored(git, main, &entry).await? {
                items.push(Item::File {
                    path: entry,
                    ignored: true,
                });
            }
            continue;
        };
        if ignored(git, main, folder).await? {
            items.push(Item::Folder {
                path: folder.to_owned(),
            });
            continue;
        }
        let files = git
            .names(
                main,
                &[&["--literal-pathspecs"][..], &matching[..], &["--", folder]].concat(),
            )
            .await
            .map_err(unread)?;
        let those = ignored_among(git, main, &files).await?;
        items.extend(those.into_iter().map(|path| Item::File {
            path,
            ignored: true,
        }));
    }
    Ok(items)
}

/// Whether git ignores `path`.
async fn ignored(git: Git<'_>, main: &Path, path: &str) -> Result<bool, Failed> {
    git.yes(main, &["check-ignore", "-q", "--", path])
        .await
        .map_err(unread)
}

/// Those of `paths`, untracked files of the project's folder, that git ignores, NUL between
/// them so that a name with anything in it is read as it is.
async fn ignored_among(git: Git<'_>, main: &Path, paths: &[String]) -> Result<Vec<String>, Failed> {
    let mut those = Vec::new();
    for some in paths.chunks(MOST_AT_ONCE) {
        let listed = [
            "--literal-pathspecs",
            "ls-files",
            "-z",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--",
        ];
        let mut args = listed.to_vec();
        args.extend(some.iter().map(String::as_str));
        those.extend(git.names(main, &args).await.map_err(unread)?);
    }
    Ok(those)
}

/// Each path once, and none of a folder carried whole.
fn once_each(mut items: Vec<Item>) -> Vec<Item> {
    items.sort_by(|one, other| one.path().cmp(other.path()));
    items.dedup_by(|later, kept| later.path() == kept.path());
    let folders: Vec<String> = items
        .iter()
        .filter_map(|item| match item {
            Item::Folder { path } => Some(format!("{path}/")),
            Item::File { .. } => None,
        })
        .collect();
    items.retain(|item| {
        !folders
            .iter()
            .any(|folder| item.path().starts_with(folder.as_str()))
    });
    items
}

/// Every file and link below `folder` of `above`, as paths of `above` in `/`.
fn files_under(above: &Path, folder: &str) -> io::Result<Vec<String>> {
    let mut files = Vec::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(above.join(&folder))? {
            let entry = entry?;
            let path = format!("{folder}/{}", entry.file_name().to_string_lossy());
            if entry.file_type()?.is_dir() {
                folders.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

/// Whether `path` of the copy lies below a link in it: what is written there would go where the
/// link leads.
fn below_a_link(copy: &Path, path: &str) -> bool {
    let mut at = copy.to_path_buf();
    let parts: Vec<Component> = Path::new(path).components().collect();
    parts
        .iter()
        .take(parts.len().saturating_sub(1))
        .any(|part| {
            at.push(part);
            at.symlink_metadata()
                .is_ok_and(|found| found.file_type().is_symlink())
        })
}

fn copy_in(main: &Path, copy: &Path, items: &[Item]) -> io::Result<Vec<Carried>> {
    let mut carried = Vec::new();
    for item in items {
        let path = item.path();
        if below_a_link(copy, path) {
            continue;
        }
        let (from, to) = (main.join(path), copy.join(path));
        match item {
            Item::Folder { .. } => {
                copy_tree(main, copy, &from, &to, 0)?;
                carried.push(Carried {
                    path: path.to_owned(),
                    sha256: None,
                });
            }
            Item::File { ignored, .. } => {
                if to.symlink_metadata().is_ok() {
                    // Never overwritten: listed only where it is what would have been carried.
                    if !same_bytes(&from, &to) {
                        continue;
                    }
                } else if !copy_one(main, copy, &from, &to, 0)? {
                    continue;
                }
                carried.push(Carried {
                    path: path.to_owned(),
                    sha256: if *ignored { None } else { hash(&to) },
                });
            }
        }
    }
    Ok(carried)
}

/// Copies the folder `from` to `to`, what is there left as it is.
fn copy_tree(main: &Path, copy: &Path, from: &Path, to: &Path, deep: u32) -> io::Result<()> {
    if deep > MOST_DEEP {
        return Err(io::Error::other("a chain of links with no end"));
    }
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (from, to) = (entry.path(), to.join(entry.file_name()));
        if entry.file_type()?.is_dir() {
            copy_tree(main, copy, &from, &to, deep + 1)?;
        } else if to.symlink_metadata().is_err() {
            copy_one(main, copy, &from, &to, deep + 1)?;
        }
    }
    Ok(())
}

/// Copies one file or link to `to`, which is not there: whether anything was made. What is no
/// file, folder or link (a socket) is left.
fn copy_one(main: &Path, copy: &Path, from: &Path, to: &Path, deep: u32) -> io::Result<bool> {
    let found = from.symlink_metadata()?;
    if let Some(above) = to.parent() {
        fs::create_dir_all(above)?;
    }
    if found.file_type().is_symlink() {
        let target = led_to(main, copy, from, fs::read_link(from)?);
        let leads_to = fs::metadata(from);
        if link(
            &target,
            to,
            leads_to.as_ref().is_ok_and(fs::Metadata::is_dir),
        )
        .is_ok()
        {
            return Ok(true);
        }
        // Where the system makes no link (Windows without the right to), what it leads to.
        return match leads_to {
            Ok(found) if found.is_dir() => copy_tree(main, copy, from, to, deep + 1).map(|()| true),
            Ok(found) if found.is_file() => fs::copy(from, to).map(|_| true),
            _ => Ok(false),
        };
    }
    if !found.is_file() {
        return Ok(false);
    }
    fs::copy(from, to)?;
    Ok(true)
}

/// What the link made in the copy for the project's link `from`, which says `target`, is to
/// say: what leads into the project's folder leads into the copy's, and what leads out of it
/// leads where it did, so a relative way out is said whole.
fn led_to(main: &Path, copy: &Path, from: &Path, target: PathBuf) -> PathBuf {
    if target.is_absolute() {
        return match target.strip_prefix(main) {
            Ok(inside) => copy.join(inside),
            Err(_) => target,
        };
    }
    let mut meant = from.parent().unwrap_or(main).to_path_buf();
    for part in target.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                meant.pop();
            }
            part => meant.push(part),
        }
    }
    if meant.starts_with(main) {
        target
    } else {
        meant
    }
}

#[cfg(unix)]
fn link(target: &Path, to: &Path, _folder: bool) -> io::Result<()> {
    std::os::unix::fs::symlink(target, to)
}

#[cfg(windows)]
fn link(target: &Path, to: &Path, folder: bool) -> io::Result<()> {
    if folder {
        std::os::windows::fs::symlink_dir(target, to)
    } else {
        std::os::windows::fs::symlink_file(target, to)
    }
}

fn same_bytes(one: &Path, other: &Path) -> bool {
    let sizes = fs::metadata(one).ok().zip(fs::metadata(other).ok());
    sizes.is_some_and(|(one, other)| one.is_file() && other.is_file() && one.len() == other.len())
        && hash(one).is_some_and(|hash_of| Some(hash_of) == hash(other))
}

/// The SHA-256 of a file's bytes, in hex.
fn hash(file: &Path) -> Option<String> {
    let mut read = fs::File::open(file).ok()?;
    let mut digest = Sha256::new();
    let mut chunk = vec![0; 64 * 1024];
    loop {
        let count = io::Read::read(&mut read, &mut chunk).ok()?;
        if count == 0 {
            break;
        }
        digest.update(chunk.get(..count)?);
    }
    Some(
        digest
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    )
}
