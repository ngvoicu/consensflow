//! Where every folder of a run that seats Pi is (K4, `live-kit-pi-of-its-own.md` section 4).
//!
//! Pi reads from every folder above the one it runs in (context files, `.agents/skills`, Git
//! metadata), and Node looks for `node_modules` in every folder above a file it loads. So every
//! folder a Pi process runs in or loads from is below one root the run made ([`Root`]), in a base
//! outside the account's home ([`Base`]), and nothing either reads lies above that root. A
//! [`Ground`] is a real folder of a root with nothing above the root: made only by the check
//! ([`Root::ground`]), asked when the root is made and again before every start of Pi.
//!
//! The names (`tests/pi-above/reads.json`, the one table; [`names`] is read from it) are each
//! asked with a lookup that follows no link: a link, whole or broken, is there; a lookup that
//! fails for any reason but a plain "not there" is a refusal, permission denied among them; so is
//! a folder that cannot be resolved. This file is held by the audit's hold on raw reads
//! (`door/rule.rs`): its lookups go through the door's readers.

use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use super::pi_said::{NoBase, NotGround, PiSaid};
use crate::Result;

/// What the name of a run's Pi root begins with, its process's id after it: `live sweep` finds a
/// root a killed run left by it, and takes it only where the root holds the run's mark ([`MARK`]).
pub const PREFIX: &str = "consensflow-live-pi-root-";

/// The file a run writes in its Pi root as it makes it, beside the door's mark of a kept folder
/// ([`crate::door::KEPT`]): the kit's words, the run's id (its process and the moment it made the
/// root), its process, and the identity of the folder it was written in. `live sweep` takes a root
/// only where this reads as a kit run's for that very folder ([`reads_as_a_kit_runs`]): a folder
/// that only has the name holds none, and a copy of a root holds one that names another folder.
pub const MARK: &str = "consensflow-live-pi-root.txt";

/// The first line of [`MARK`].
const MARK_WORDS: &str = "the Pi root of a live kit run";

/// What [`MARK`] holds for the root of the process `pid`, made at `made` (milliseconds since the
/// epoch), whose folder is `identity`.
pub fn mark_text(pid: u32, made: i64, identity: Identity) -> String {
    format!(
        "{MARK_WORDS}\nrun {pid}-{made}\npid {pid}\nfolder {} {}\n",
        identity.0, identity.1
    )
}

/// Whether `text`, a root's [`MARK`], is a kit run's mark for the root named for the process
/// `pid` whose folder is now `identity`: the kit's words, a run's id of that process, that
/// process, and that folder.
pub fn reads_as_a_kit_runs(text: &str, pid: u32, identity: Identity) -> bool {
    let mut lines = text.lines();
    let (Some(words), Some(run), Some(said_pid), Some(folder), None) = (
        lines.next(),
        lines.next(),
        lines.next(),
        lines.next(),
        lines.next(),
    ) else {
        return false;
    };
    let run_of = run
        .strip_prefix("run ")
        .and_then(|run| run.split_once('-'))
        .is_some_and(|(of, made)| of == pid.to_string() && made.parse::<i64>().is_ok());
    words == MARK_WORDS
        && run_of
        && said_pid == format!("pid {pid}")
        && folder == format!("folder {} {}", identity.0, identity.1)
}

/// The identity of the folder `path` (following no link), as the root's mark names it.
pub fn identity_of(path: &Path) -> io::Result<Identity> {
    door_identity(path)
}

/// The table of what Pi's loader, Node and the other harnesses read from a folder above their
/// own, by group, as `tests/pi-above/reads.json` holds it.
const READS: &str = include_str!("../../tests/pi-above/reads.json");

/// Every name of the table ([`READS`]), each the first name of its entry (`.agents/skills` is
/// looked for as `.agents`).
pub fn names() -> &'static [&'static str] {
    static NAMES: OnceLock<Vec<&'static str>> = OnceLock::new();
    NAMES.get_or_init(|| {
        // The table is the crate's own file, read at its build: one that is not a table of lists of
        // text names nothing, and the rule test of the table fails on it.
        let table: serde_json::Value = serde_json::from_str(READS).unwrap_or_default();
        let mut names: Vec<&'static str> = Vec::new();
        let groups: Vec<&serde_json::Value> = table
            .as_object()
            .map(|table| table.values().collect())
            .unwrap_or_default();
        for group in groups {
            for name in group
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|name| name.as_str())
            {
                let first = name.split('/').next().unwrap_or_default();
                if !first.is_empty() && !names.contains(&first) {
                    names.push(Box::leak(first.to_owned().into_boxed_str()));
                }
            }
        }
        names
    })
}

/// What a lookup that follows no link found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    /// A folder.
    Folder,
    /// A file, or anything else that is no folder and no link.
    File,
    /// A link, whole or broken.
    Link,
}

/// The identity of a folder: its device and its number, where the platform has them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Identity(u64, u64);

/// The lookups the check asks, as arguments: the door's readers in a run
/// ([`Looks::door`]), a test's own where it needs a failure the system will not give.
pub struct Looks<'a> {
    /// What is at a path, following no link.
    pub lstat: &'a dyn Fn(&Path) -> io::Result<Found>,
    /// Where a path resolves.
    pub canonical: &'a dyn Fn(&Path) -> io::Result<PathBuf>,
    /// Where a link points, as it is written.
    pub read_link: &'a dyn Fn(&Path) -> io::Result<PathBuf>,
    /// A folder's identity.
    pub identity: &'a dyn Fn(&Path) -> io::Result<Identity>,
    /// A folder's owner and mode bits.
    pub rights: &'a dyn Fn(&Path) -> io::Result<(u32, u32)>,
    /// The account's own user number.
    pub account: u32,
}

fn door_lstat(path: &Path) -> io::Result<Found> {
    let meta = crate::door::reads::symlink_metadata(path)?;
    let kind = meta.file_type();
    Ok(if kind.is_symlink() {
        Found::Link
    } else if kind.is_dir() {
        Found::Folder
    } else {
        Found::File
    })
}

fn door_identity(path: &Path) -> io::Result<Identity> {
    let meta = crate::door::reads::symlink_metadata(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        Ok(Identity(meta.dev(), meta.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        Err(io::Error::other("no folder identity on this platform"))
    }
}

fn door_rights(path: &Path) -> io::Result<(u32, u32)> {
    let meta = crate::door::reads::symlink_metadata(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        Ok((meta.uid(), meta.mode()))
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        Err(io::Error::other("no rights to read on this platform"))
    }
}

fn account_number() -> u32 {
    #[cfg(unix)]
    {
        nix::unistd::geteuid().as_raw()
    }
    #[cfg(not(unix))]
    {
        0
    }
}

impl Looks<'static> {
    /// The door's own readers.
    pub fn door() -> Looks<'static> {
        Looks {
            lstat: &door_lstat,
            canonical: &|path| crate::door::reads::canonicalize(path),
            read_link: &|path| crate::door::reads::read_link(path),
            identity: &door_identity,
            rights: &door_rights,
            account: account_number(),
        }
    }
}

/// Mode bits: another account may write; only a folder's owner may rename or remove in it.
const OTHERS_WRITE: u32 = 0o022;
const STICKY: u32 = 0o1000;
const GROUP_OR_OTHERS: u32 = 0o077;

/// The system's own two names for its temp folders on a Mac, which a base is resolved through:
/// `/var` and `/tmp`, each a link into `/private`. Any other link refuses a base.
fn system_link(prefix: &Path, target: &Path) -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    for (name, inside) in [("/var", "private/var"), ("/tmp", "private/tmp")] {
        let written = [Path::new(inside), &Path::new("/").join(inside)];
        if prefix == Path::new(name) && written.contains(&target) {
            return Some(Path::new("/").join(inside));
        }
    }
    None
}

/// `path` resolved, every link on the way but the system's own two refused.
fn resolved(path: &Path, looks: &Looks) -> std::result::Result<PathBuf, NoBase> {
    if !path.is_absolute() {
        return Err(NoBase::Unresolved);
    }
    let mut at = PathBuf::new();
    for part in path.components() {
        match part {
            Component::RootDir | Component::Prefix(_) => at.push(part.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => return Err(NoBase::Unresolved),
            Component::Normal(name) => {
                at.push(name);
                match (looks.lstat)(&at) {
                    Ok(Found::Link) => {
                        let target = (looks.read_link)(&at).map_err(|_| NoBase::Unreadable)?;
                        at = system_link(&at, &target).ok_or(NoBase::Link)?;
                    }
                    Ok(Found::Folder) => {}
                    Ok(Found::File) => return Err(NoBase::Unresolved),
                    Err(failed) if failed.kind() == io::ErrorKind::NotFound => {
                        return Err(NoBase::Unresolved)
                    }
                    Err(_) => return Err(NoBase::Unreadable),
                }
            }
        }
    }
    Ok(at)
}

/// Where a run that seats Pi makes its root: outside the account's home, resolved, and one the
/// account owns or a shared one the system keeps so that only a folder's owner can rename or
/// remove it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Base(PathBuf);

impl Base {
    /// The base of this run: `--base <folder>` where the run names one; else the temp folder the
    /// run has, where that is outside the account's home; else the system's shared place (`/tmp`).
    pub fn of_run() -> Result<Base> {
        if cfg!(windows) {
            return Err(PiSaid::NotProvedHere {
                pin: super::own_pi::pin().version.clone(),
                platform: "Windows",
            }
            .into());
        }
        let home = super::machine::home()?;
        let named = super::option("base").map(PathBuf::from);
        Ok(Self::chosen(
            named.as_deref(),
            &std::env::temp_dir(),
            &home,
            &Looks::door(),
        )?)
    }

    /// The base by the rule, for a run that named `named` (`--base`), whose temp folder is `temp`,
    /// on an account whose home is `home`.
    pub fn chosen(
        named: Option<&Path>,
        temp: &Path,
        home: &Path,
        looks: &Looks,
    ) -> std::result::Result<Base, PiSaid> {
        let home_spellings: Vec<PathBuf> = [Some(home.to_path_buf()), (looks.canonical)(home).ok()]
            .into_iter()
            .flatten()
            .collect();
        let in_home = |path: &Path| home_spellings.iter().any(|home| path.starts_with(home));
        let judge = |given: &Path| -> std::result::Result<Base, NoBase> {
            let real = resolved(given, looks)?;
            if in_home(&real) || in_home(given) {
                return Err(NoBase::InHome);
            }
            let (owner, mode) = (looks.rights)(&real).map_err(|_| NoBase::Unreadable)?;
            let shared = owner == 0 && mode & STICKY != 0;
            if owner != looks.account && !shared {
                return Err(NoBase::NotOwned);
            }
            if mode & OTHERS_WRITE != 0 && mode & STICKY == 0 {
                return Err(NoBase::OthersWrite);
            }
            Ok(Base(real))
        };
        if let Some(named) = named {
            return judge(named).map_err(|why| PiSaid::NoBase { why });
        }
        let temp_in_home = in_home(temp) || resolved(temp, looks).is_ok_and(|real| in_home(&real));
        let mut last = NoBase::NoneClear;
        let candidates: Vec<&Path> = if temp_in_home {
            vec![Path::new("/tmp")]
        } else {
            vec![temp, Path::new("/tmp")]
        };
        for candidate in candidates {
            match judge(candidate) {
                Ok(base) => return Ok(base),
                Err(why) => last = why,
            }
        }
        Err(PiSaid::NoBase { why: last })
    }

    /// The base, by its resolved spelling.
    pub fn path(&self) -> &Path {
        &self.0
    }
}

struct RootInner {
    path: PathBuf,
    identity: Identity,
    /// The folder, taken away through the door when the root goes.
    made: Mutex<Option<crate::door::Made>>,
}

impl RootInner {
    /// The login copies made below the root, each by its path, the install's own among them:
    /// taken before any walk of the root (T-2473).
    fn logins(&self) -> Vec<PathBuf> {
        let mut copies = crate::live::copies::below(&self.path);
        copies.push(self.path.join("agent/auth.json"));
        copies
    }
}

impl Drop for RootInner {
    fn drop(&mut self) {
        crate::live::copies::end(&self.logins());
    }
}

/// One new folder in a base, made by the door's allocation for the account alone (mode 0700,
/// owned by the account, checked after making and before a login is written). Everything of the
/// run's Pi is below it ([`super::own_pi`]).
#[derive(Clone)]
pub struct Root(Arc<RootInner>);

impl std::fmt::Debug for Root {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_tuple("Root").field(&self.0.path).finish()
    }
}

impl Root {
    /// A new root in `base`, its name begun with `name`: refused where it is not the account's
    /// alone, or where anything of the table lies above it.
    pub fn made_in(base: &Base, name: &str) -> Result<Root> {
        let made =
            crate::door::made_in(base.path(), &format!("{name}-")).map_err(|_| PiSaid::NoBase {
                why: NoBase::Unreadable,
            })?;
        let path = made.path().to_path_buf();
        // For the account alone, whatever the account's file-creation mask gave it.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            crate::door::set_permissions(&path, std::fs::Permissions::from_mode(0o700))
                .map_err(|_| PiSaid::RootNotPrivate)?;
        }
        let looks = Looks::door();
        let identity = (looks.identity)(&path).map_err(|_| PiSaid::RootNotPrivate)?;
        // The run's mark, before anything else is in it: what `live sweep` knows the root by.
        crate::door::write(
            path.join(MARK),
            mark_text(
                std::process::id(),
                jiff::Timestamp::now().as_millisecond(),
                identity,
            ),
        )
        .map_err(|_| PiSaid::RootNotPrivate)?;
        let root = Root(Arc::new(RootInner {
            path,
            identity,
            made: Mutex::new(Some(made)),
        }));
        root.check_private(&looks)?;
        above_clear(base.path(), &looks)?;
        Ok(root)
    }

    /// A root at `path` the caller made itself, of `identity`: a test's.
    #[cfg(all(test, unix))]
    pub(crate) fn at(path: &Path, identity: Identity) -> Root {
        Root(Arc::new(RootInner {
            path: path.to_path_buf(),
            identity,
            made: Mutex::new(None),
        }))
    }

    /// The root's path.
    pub fn path(&self) -> &Path {
        &self.0.path
    }

    /// Whether the root is still the account's alone: the folder the door made, a folder and no
    /// link, owned by the account, readable by nobody else.
    pub fn check_private(&self, looks: &Looks) -> std::result::Result<(), PiSaid> {
        match (looks.lstat)(self.path()) {
            Ok(Found::Folder) => {}
            _ => return Err(PiSaid::RootNotPrivate),
        }
        if (looks.identity)(self.path()).ok() != Some(self.0.identity) {
            return Err(PiSaid::RootNotPrivate);
        }
        let (owner, mode) = (looks.rights)(self.path()).map_err(|_| PiSaid::RootNotPrivate)?;
        if owner != looks.account || mode & GROUP_OR_OTHERS != 0 {
            return Err(PiSaid::RootNotPrivate);
        }
        Ok(())
    }

    /// The folder `name` of the root, made where it is not there.
    pub fn folder(&self, name: &str) -> Result<PathBuf> {
        let folder = self.path().join(name);
        crate::door::make_dir(&folder)?;
        Ok(folder)
    }

    /// `below` as a ground of this root: the check, every time it is asked.
    pub fn ground(&self, below: &Path) -> Result<Ground> {
        Ok(self.ground_with(below, &Looks::door())?)
    }

    /// [`Root::ground`], on `looks`.
    pub fn ground_with(&self, below: &Path, looks: &Looks) -> std::result::Result<Ground, PiSaid> {
        check(self.path(), self.0.identity, below, looks)?;
        Ok(Ground {
            root: self.clone(),
            path: below.to_path_buf(),
        })
    }

    /// Keeps the root for a person to look at (`--keep`), marked kept ([`crate::door::KEPT`]) so
    /// that no sweep takes it, with no copy of a login in it: every harness home of the run's below
    /// it (`consensflow-live-home-…`, which holds the windows' copy) and the install's own
    /// `agent/auth.json` are taken away first. Every other file a step wrote there, outside the
    /// kit's own places ([`KITS`]), is masked ([`crate::live::pi_kept::masked_report`]) and made the
    /// account's alone. Where it is; none where it was taken already, or where the clean-up could
    /// not be made whole (a folder that cannot be listed, a copy that cannot be taken, a file that
    /// cannot be read, written or is no text): then it goes as it would have.
    pub fn keep_without_logins(&self) -> Option<PathBuf> {
        let mut made = self.0.made.lock().unwrap_or_else(PoisonError::into_inner);
        made.as_ref()?;
        // First, and by their paths, whatever else of the keep fails or cannot be listed.
        let left = crate::live::copies::remove_all(&self.0.logins());
        if !left.is_empty() {
            for line in &left {
                super::said(line);
            }
            return None;
        }
        let door = crate::door::Door::of_run();
        let copies: Vec<PathBuf> = crate::door::reads::read_dir(self.path())
            .ok()?
            .into_iter()
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with(crate::live::isolation::PREFIX))
            })
            .collect();
        for copy in copies {
            if !door.remove_in_made(&copy).is_gone() {
                return None;
            }
        }
        mask_what_the_steps_wrote(self.path(), self.path())?;
        made.take().map(|mut made| made.keep())
    }

    /// Takes the root away through the door, now.
    pub fn remove(&self) {
        crate::live::copies::end(&self.0.logins());
        let made = self
            .0
            .made
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        drop(made);
    }
}

/// The places of a root the kit itself fills, with published bytes or words of its own: the
/// installed program, the launcher, npm's downloads and its two empty configurations, and the
/// run's mark. What a step writes anywhere else is masked before a root is kept.
const KITS: [&str; 6] = [
    "program",
    "bin",
    "npm/cache",
    "npm/userconfig",
    "npm/globalconfig",
    MARK,
];

/// Masks each file below `folder` of the root `root` outside [`KITS`]: none where one cannot be
/// listed, read or written, or is no text. A link is kept as the link it is.
fn mask_what_the_steps_wrote(root: &Path, folder: &Path) -> Option<()> {
    for path in crate::door::reads::read_dir(folder).ok()? {
        let below = path.strip_prefix(root).ok()?;
        if KITS.iter().any(|place| below == Path::new(place)) {
            continue;
        }
        let found = crate::door::reads::symlink_metadata(&path).ok()?;
        if found.is_dir() {
            mask_what_the_steps_wrote(root, &path)?;
        } else if found.is_file() {
            let text = crate::door::reads::read_to_string(&path).ok()?;
            crate::door::write(&path, crate::live::pi_kept::masked_report(&text)).ok()?;
            #[cfg(unix)]
            crate::door::set_permissions(
                &path,
                std::os::unix::fs::PermissionsExt::from_mode(0o600),
            )
            .ok()?;
        }
    }
    Some(())
}

/// A real folder of a root, with nothing of the table above the root: made only by the check.
#[derive(Clone)]
pub struct Ground {
    root: Root,
    path: PathBuf,
}

impl std::fmt::Debug for Ground {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_tuple("Ground").field(&self.path).finish()
    }
}

impl Ground {
    /// The folder.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The root it is a folder of.
    pub fn root(&self) -> &Root {
        &self.root
    }

    /// The check again, as it is asked before every start of Pi.
    pub fn again(&self) -> Result<()> {
        self.again_with(&Looks::door()).map_err(Into::into)
    }

    /// [`Ground::again`], on `looks`.
    pub fn again_with(&self, looks: &Looks) -> std::result::Result<(), PiSaid> {
        check(self.root.path(), self.root.0.identity, &self.path, looks)
    }
}

/// Rule 1: in every folder from `base` (the root's parent) to the file system's root, none of the
/// table's names is there, each looked for with a lookup that follows no link.
pub fn above_clear(base: &Path, looks: &Looks) -> std::result::Result<(), PiSaid> {
    for (folders, folder) in base.ancestors().enumerate() {
        match (looks.canonical)(folder) {
            Ok(real) if real == folder => {}
            _ => return Err(PiSaid::AboveUnreadable { folders }),
        }
        for &name in names() {
            match (looks.lstat)(&folder.join(name)) {
                Ok(_) => return Err(PiSaid::Above { name, folders }),
                Err(failed) if failed.kind() == io::ErrorKind::NotFound => {}
                Err(_) => return Err(PiSaid::AboveUnreadable { folders }),
            }
        }
    }
    Ok(())
}

/// The one check, of `below` as a folder a Pi process is given in the root `root` of
/// `identity`: above the root is clear; `below` is a real folder of the root's; a `.git` between
/// it and the root is a real folder with no `commondir`.
pub fn check(
    root: &Path,
    identity: Identity,
    below: &Path,
    looks: &Looks,
) -> std::result::Result<(), PiSaid> {
    let not = |why| PiSaid::NotGround { why };
    let Some(base) = root.parent() else {
        return Err(not(NotGround::Outside));
    };
    above_clear(base, looks)?;
    if (looks.identity)(root).ok() != Some(identity)
        || (looks.lstat)(root).ok() != Some(Found::Folder)
    {
        return Err(not(NotGround::RootChanged));
    }
    match (looks.lstat)(below) {
        Ok(Found::Folder) => {}
        Ok(Found::Link) => return Err(not(NotGround::Link)),
        Ok(Found::File) => return Err(not(NotGround::NotFolder)),
        Err(failed) if failed.kind() == io::ErrorKind::NotFound => {
            return Err(not(NotGround::Missing))
        }
        Err(_) => return Err(not(NotGround::Unreadable)),
    }
    match (looks.canonical)(below) {
        Ok(real) if real == below => {}
        Ok(_) => return Err(not(NotGround::Spelled)),
        Err(_) => return Err(not(NotGround::Unreadable)),
    }
    if !below.starts_with(root) {
        return Err(not(NotGround::Outside));
    }
    // Rule 3: Pi follows `gitdir` and `commondir` wherever they point.
    for folder in below.ancestors() {
        match (looks.lstat)(&folder.join(".git")) {
            Ok(Found::Folder) => match (looks.lstat)(&folder.join(".git").join("commondir")) {
                Err(failed) if failed.kind() == io::ErrorKind::NotFound => {}
                Ok(_) => return Err(not(NotGround::GitCommondir)),
                Err(_) => return Err(not(NotGround::Unreadable)),
            },
            Ok(Found::File) => return Err(not(NotGround::GitFile)),
            Ok(Found::Link) => return Err(not(NotGround::GitLink)),
            Err(failed) if failed.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return Err(not(NotGround::Unreadable)),
        }
        if folder == root {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
