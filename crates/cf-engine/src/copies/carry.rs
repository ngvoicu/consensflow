//! What a fresh checkout lacks, carried into a copy, copied and never linked (D1a decisions 18
//! and 19): one fixed list of the harnesses' project files, each where it is in the project's
//! folder and git does not track it, and the paths `.worktreeinclude` names where git ignores
//! them. Only what the checkout lacks is carried and listed: what the copy's branch tracks is the
//! checkout's own. What is there in the copy is never overwritten, nothing is written through a
//! link of the copy's, and a file is written whole or not at all. The row lists each carried
//! file, with its hash where git does not ignore it; a folder git ignores is one line.

use std::collections::hash_map::RandomState;
use std::collections::HashSet;
use std::fs;
use std::hash::{BuildHasher, Hasher};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use cf_ledger::Carried;
use sha2::{Digest, Sha256};

use super::paths::{below, resolved};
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

/// What a carry did: what the row lists, and the paths it left because a link of the copy's
/// stood where they would go.
pub(super) struct Done {
    pub(super) carried: Vec<Carried>,
    pub(super) left: Vec<String>,
}

/// Carries what a checkout lacks from the project's folder `main` into the copy's `copy`.
/// `recovering` where the copy was there before this launch and its carry is not known to have
/// finished: a file of the copy's where one is to be carried, differing from the project's and
/// not the checkout's, may be half of one, and fails the carry with everything as it is.
pub(super) async fn carry(
    git: Git<'_>,
    host: &dyn CopyHost,
    main: &Path,
    copy: &Path,
    recovering: bool,
) -> Result<Done, Failed> {
    let mut items = harness_files(git, host, main).await?;
    items.extend(included(git, main).await?);
    let items = lacking(git, host, main, copy, once_each(items)).await?;
    let (main, copy) = (main.to_path_buf(), copy.to_path_buf());
    let done = apart(host, move || Ok(copy_in(&main, &copy, &items, recovering)))
        .await
        .map_err(cannot)?;
    match done {
        Ok(done) => Ok(done),
        Err(Stopped::Half(path)) => Err(Failed::new(
            CopyFailure::HalfCarried,
            format!("{path} in the copy differs from the project's"),
        )),
        Err(Stopped::Io(cause)) => Err(cannot(cause.to_string())),
    }
}

/// `items` less what the copy's checkout has of its own: a file its branch tracks is left out,
/// and a folder with such files in it is carried file by file, those left out.
async fn lacking(
    git: Git<'_>,
    host: &dyn CopyHost,
    main: &Path,
    copy: &Path,
    items: Vec<Item>,
) -> Result<Vec<Item>, Failed> {
    let paths: Vec<&str> = items.iter().map(Item::path).collect();
    let mut tracked = HashSet::new();
    for some in paths.chunks(MOST_AT_ONCE) {
        let mut args = vec!["--literal-pathspecs", "ls-files", "-z", "--"];
        args.extend_from_slice(some);
        tracked.extend(git.names(copy, &args).await.map_err(unread)?);
    }
    let mut lacking = Vec::new();
    for item in items {
        match item {
            Item::File { ref path, .. } if tracked.contains(path) => {}
            Item::Folder { ref path }
                if tracked
                    .iter()
                    .any(|file| file.starts_with(&format!("{path}/")) || file == path) =>
            {
                let (above, folder) = (main.to_path_buf(), path.clone());
                let files = apart(host, move || files_under(&above, &folder))
                    .await
                    .map_err(cannot)?;
                lacking.extend(
                    files
                        .into_iter()
                        .filter(|file| !tracked.contains(file))
                        .map(|path| Item::File {
                            path,
                            ignored: true,
                        }),
                );
            }
            item => lacking.push(item),
        }
    }
    Ok(lacking)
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

/// Why a carry stopped.
enum Stopped {
    /// A file of the copy's may be half of one carried before.
    Half(String),
    Io(io::Error),
}

impl From<io::Error> for Stopped {
    fn from(cause: io::Error) -> Self {
        Stopped::Io(cause)
    }
}

/// What of a path of the copy stands in the way of writing it.
#[derive(Debug, PartialEq, Eq)]
enum Way {
    /// Nothing is there, and every folder above that is there is a folder.
    Free,
    /// Something is there, and no link is on the way to it or is it.
    Taken,
    /// A link is on the way or is there, or a folder on the way is no folder: nothing is
    /// written, and nothing is read through it.
    Barred,
}

/// The way to `path` of `copy`, judged part by part, with nothing followed (D1a: nothing is
/// written through a link).
fn way(copy: &Path, path: &Path) -> Way {
    let mut at = copy.to_path_buf();
    let mut parts = path.components().peekable();
    while let Some(part) = parts.next() {
        at.push(part);
        let Ok(found) = at.symlink_metadata() else {
            return Way::Free;
        };
        let last = parts.peek().is_none();
        if found.file_type().is_symlink() || (!last && !found.is_dir()) {
            return Way::Barred;
        }
    }
    Way::Taken
}

/// Makes the folders of `path` of `copy` that are not there, one by one: whether every one is
/// a folder of the copy's own.
fn make_folders(copy: &Path, path: &Path) -> io::Result<bool> {
    let mut at = copy.to_path_buf();
    for part in path.components() {
        at.push(part);
        match at.symlink_metadata() {
            Ok(found) if found.is_dir() => {}
            Ok(_) => return Ok(false),
            Err(_) => fs::create_dir(&at)?,
        }
    }
    Ok(true)
}

/// What the copy of a carry works in.
struct Dest<'a> {
    main: &'a Path,
    copy: &'a Path,
    /// The paths a link of the copy's stood in the way of.
    left: Vec<String>,
}

fn copy_in(main: &Path, copy: &Path, items: &[Item], recovering: bool) -> Result<Done, Stopped> {
    let mut into = Dest {
        main,
        copy,
        left: Vec::new(),
    };
    let mut carried = Vec::new();
    for item in items {
        let path = item.path();
        let from = main.join(path);
        match item {
            Item::Folder { .. } => {
                if into.copy_tree(&from, Path::new(path), 0)? {
                    carried.push(Carried {
                        path: path.to_owned(),
                        sha256: None,
                    });
                }
            }
            Item::File { ignored, .. } => {
                let to = copy.join(path);
                match way(copy, Path::new(path)) {
                    // A link already as the one that would be made is what was carried before.
                    Way::Barred if into.same_link(&from, Path::new(path)) => {}
                    Way::Barred => {
                        into.left.push(path.to_owned());
                        continue;
                    }
                    // Never overwritten: listed only where it is what would have been carried.
                    Way::Taken if same_bytes(&from, &to) => {}
                    Way::Taken if recovering => return Err(Stopped::Half(path.to_owned())),
                    Way::Taken => continue,
                    Way::Free => {
                        if !into.copy_one(&from, Path::new(path), 0)? {
                            continue;
                        }
                    }
                }
                carried.push(Carried {
                    path: path.to_owned(),
                    sha256: if *ignored { None } else { hash(&to) },
                });
            }
        }
    }
    Ok(Done {
        carried,
        left: into.left,
    })
}

impl Dest<'_> {
    /// Copies the folder `from` to `path` of the copy, what is there left as it is: whether
    /// the folder is one of the copy's.
    fn copy_tree(&mut self, from: &Path, path: &Path, deep: u32) -> io::Result<bool> {
        if deep > MOST_DEEP {
            return Err(io::Error::other("a chain of links with no end"));
        }
        if way(self.copy, path) == Way::Barred || !make_folders(self.copy, path)? {
            self.left.push(path.to_string_lossy().into_owned());
            return Ok(false);
        }
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            let (from, path) = (entry.path(), path.join(entry.file_name()));
            if entry.file_type()?.is_dir() {
                self.copy_tree(&from, &path, deep + 1)?;
            } else {
                match way(self.copy, &path) {
                    Way::Free => {
                        self.copy_one(&from, &path, deep + 1)?;
                    }
                    Way::Barred if !self.same_link(&from, &path) => {
                        self.left.push(path.to_string_lossy().into_owned());
                    }
                    Way::Barred | Way::Taken => {}
                }
            }
        }
        Ok(true)
    }

    /// Whether `path` of the copy is already the link that would be made for `from`, its
    /// folders the copy's own.
    fn same_link(&self, from: &Path, path: &Path) -> bool {
        let above = path.parent().unwrap_or(Path::new(""));
        let to = self.copy.join(path);
        way(self.copy, above) != Way::Barred
            && fs::read_link(from).is_ok_and(|said| {
                fs::read_link(&to)
                    .is_ok_and(|made| made == led_to(self.main, self.copy, from, &to, said))
            })
    }

    /// Copies one file or link to `path` of the copy, which is not there and whose way is free:
    /// whether anything was made. What is no file, folder or link (a socket) is left.
    fn copy_one(&mut self, from: &Path, path: &Path, deep: u32) -> io::Result<bool> {
        let found = from.symlink_metadata()?;
        if !make_folders(self.copy, path.parent().unwrap_or(Path::new("")))? {
            self.left.push(path.to_string_lossy().into_owned());
            return Ok(false);
        }
        let to = self.copy.join(path);
        if found.file_type().is_symlink() {
            let target = led_to(self.main, self.copy, from, &to, fs::read_link(from)?);
            let leads_to = fs::metadata(from);
            if link(
                &target,
                &to,
                leads_to.as_ref().is_ok_and(fs::Metadata::is_dir),
            )
            .is_ok()
            {
                return Ok(true);
            }
            // Where the system makes no link (Windows without the right to), what it leads to.
            return match leads_to {
                Ok(found) if found.is_dir() => self.copy_tree(from, path, deep + 1),
                Ok(found) if found.is_file() => write_whole(from, &to).map(|()| true),
                _ => Ok(false),
            };
        }
        if !found.is_file() {
            return Ok(false);
        }
        write_whole(from, &to)?;
        Ok(true)
    }
}

/// The most names tried for a temporary folder before the write is given up: one is taken only
/// by chance.
const MOST_NAMES: u32 = 16;

/// A short name of its own for a temporary folder, new each time it is asked for.
fn temporary_name() -> String {
    // The standard library's randomly keyed hasher: a new key, and so a new number, each time.
    format!(".cf-{:016x}", RandomState::new().build_hasher().finish())
}

/// Copies the file `from` to `to`, which is not there, whole or not at all.
fn write_whole(from: &Path, to: &Path) -> io::Result<()> {
    write_through(from, to, temporary_name)
}

/// Copies `from` into a temporary folder beside `to`, named by `names`, then renames the file
/// to `to`. The folder is made only where nothing is by that name, so nothing that is there is
/// opened or replaced, and only the folder made here and the file in it are ever deleted. The
/// copy is the system's own (D1a decision 18), which clones the file where the volume can
/// (APFS), taking no disk of its own.
fn write_through(from: &Path, to: &Path, mut names: impl FnMut() -> String) -> io::Result<()> {
    let mut taken = 0;
    let folder = loop {
        let folder = to.with_file_name(names());
        match fs::create_dir(&folder) {
            Ok(()) => break folder,
            Err(cause) if cause.kind() == io::ErrorKind::AlreadyExists && taken < MOST_NAMES => {
                taken += 1;
            }
            Err(cause) => return Err(cause),
        }
    };
    let beside = folder.join("f");
    let renamed = fs::copy(from, &beside).and_then(|_| fs::rename(&beside, to));
    if renamed.is_err() {
        let _ = fs::remove_file(&beside);
    }
    // Empty by now; one that is not stays, and what it holds with it.
    let _ = fs::remove_dir(&folder);
    renamed
}

/// What the link made at `to` of the copy for the project's link `from`, which says `target`,
/// is to say. What leads into the project's folder, by whatever way it is written, leads to the
/// same place in the copy: a relative way that does so from there is kept as it was said. What
/// leads out of the project leads where it did, so a relative way out is said whole.
fn led_to(main: &Path, copy: &Path, from: &Path, to: &Path, target: PathBuf) -> PathBuf {
    let said = from.parent().unwrap_or(main).join(&target);
    // Where it leads, its last part not followed: a link to a link stays one.
    let place = match (said.parent(), said.file_name()) {
        (Some(above), Some(name)) => resolved(above).map(|above| above.join(name)),
        _ => resolved(&said),
    };
    let Some(place) = place else {
        return target;
    };
    let Some(inside) = below(&place, main) else {
        // Said as the engine names a folder: Windows' canonical names are ones a link and
        // programs do not take (`cf_base::file::real_path`).
        return match (target.is_absolute(), said.parent(), said.file_name()) {
            (false, Some(above), Some(name)) => cf_base::file::real_path(above).join(name),
            (false, _, _) => cf_base::file::real_path(&said),
            (true, _, _) => target,
        };
    };
    let goal = copy.join(&inside);
    if target.is_absolute() {
        return goal;
    }
    let beside = to.parent().unwrap_or(copy);
    if lexical(&beside.join(&target)) == goal {
        return target;
    }
    relative(beside, &goal)
}

/// `path` with its `.` and `..` taken out as they are written.
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            part => out.push(part),
        }
    }
    out
}

/// The relative way from the folder `from` to `goal`.
fn relative(from: &Path, goal: &Path) -> PathBuf {
    let from: Vec<Component> = from.components().collect();
    let goal: Vec<Component> = goal.components().collect();
    let common = from
        .iter()
        .zip(&goal)
        .take_while(|(one, other)| one == other)
        .count();
    let mut way: PathBuf = from.iter().skip(common).map(|_| "..").collect();
    way.extend(goal.iter().skip(common));
    if way.as_os_str().is_empty() {
        way.push(".");
    }
    way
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

/// Whether `path` of the copy `copy` is the link carrying the project's own link at `path` of
/// `main` would make now, its folders the copy's own (a carried link Remove deletes itself).
pub(super) fn is_carried_link(main: &Path, copy: &Path, path: &str) -> bool {
    let dest = Dest {
        main,
        copy,
        left: Vec::new(),
    };
    dest.same_link(&main.join(path), Path::new(path))
}

/// The SHA-256 of a file's bytes, in hex.
pub(super) fn hash(file: &Path) -> Option<String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_temporary_file_never_opens_or_replaces_what_is_there() {
        let folder = tempfile::tempdir().unwrap();
        let at = folder.path();
        fs::write(at.join("source"), "new").unwrap();
        fs::write(at.join(".cf-theirs"), "theirs").unwrap();
        let mut names = [".cf-theirs", ".cf-ours"].into_iter();
        write_through(&at.join("source"), &at.join("to"), || {
            names.next().unwrap_or(".cf-theirs").to_owned()
        })
        .unwrap();
        assert_eq!(fs::read_to_string(at.join(".cf-theirs")).unwrap(), "theirs");
        assert_eq!(fs::read_to_string(at.join("to")).unwrap(), "new");
        assert!(
            !at.join(".cf-ours").exists(),
            "renamed over the destination"
        );
        // Every name taken: given up, and nothing there is touched or deleted.
        let gave_up = write_through(&at.join("source"), &at.join("other"), || {
            ".cf-theirs".to_owned()
        });
        assert_eq!(gave_up.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(at.join(".cf-theirs")).unwrap(), "theirs");
        assert!(!at.join("other").exists());
    }

    /// A clone keeps what it was cloned from has, its time of change included; bytes written
    /// into a new file do not.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_file_is_carried_by_the_systems_own_copy() {
        let folder = tempfile::tempdir().unwrap();
        let at = folder.path();
        fs::write(at.join("source"), "new").unwrap();
        let then = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        fs::File::options()
            .write(true)
            .open(at.join("source"))
            .unwrap()
            .set_modified(then)
            .unwrap();
        write_whole(&at.join("source"), &at.join("to")).unwrap();
        assert_eq!(
            fs::metadata(at.join("to")).unwrap().modified().unwrap(),
            then
        );
    }

    #[test]
    fn a_temporary_folder_that_is_there_is_not_written_into() {
        let folder = tempfile::tempdir().unwrap();
        let at = folder.path();
        fs::write(at.join("source"), "new").unwrap();
        fs::create_dir(at.join(".cf-theirs")).unwrap();
        fs::write(at.join(".cf-theirs").join("f"), "theirs").unwrap();
        let mut names = [".cf-theirs", ".cf-ours"].into_iter();
        write_through(&at.join("source"), &at.join("to"), || {
            names.next().unwrap_or(".cf-theirs").to_owned()
        })
        .unwrap();
        assert_eq!(
            fs::read_to_string(at.join(".cf-theirs").join("f")).unwrap(),
            "theirs"
        );
        assert_eq!(fs::read_to_string(at.join("to")).unwrap(), "new");
        assert!(
            !at.join(".cf-ours").exists(),
            "the folder of this write is gone"
        );
    }

    #[test]
    fn a_temporary_name_is_short_and_new_each_time() {
        let (one, other) = (temporary_name(), temporary_name());
        assert_ne!(one, other);
        assert_eq!(one.len(), 20, "{one}");
        assert!(one.starts_with(".cf-"), "{one}");
    }
}
