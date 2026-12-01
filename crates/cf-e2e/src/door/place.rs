//! The write door's judge (K3, `live-kit-isolation-doors.md` section 3): every writer, allocation
//! and removal of the kit asks [`judge`] first, then acts on the path it resolved. It keeps
//! nothing between calls: the place and every protected root are resolved now, each time.
//!
//! 1. **Resolve.** A path resolves to its deepest part that is there, through every link in the
//!    order the system walks it, with the names that are not there appended. A `..` among the
//!    absent names is refused. A link that leads nowhere counts as its own name and as where it
//!    points. A resolution that fails for any reason but absence refuses.
//! 2. **Inside.** A place that resolves to a protected root or below one is refused, so a root
//!    that is not there yet protects the names it would have: nothing is made in an absent
//!    `~/.codex`. Names are compared as the file system compares them: in any case on a volume
//!    that is not case-sensitive (the default on a Mac and on Windows), the absent ones too.
//! 3. **The tree.** A removal, and both ends of a rename, are also refused where any root
//!    resolves to the tree or inside it.
//! 4. **The ground**, by the act ([`Act`]).

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

/// What a caller is about to do at a place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    /// Make a folder of a random name in the place: nothing more is needed than that the place
    /// is outside every root. Missing folders above it are made one at a time, each new.
    Allocate,
    /// Make the exact file or folder a caller named, new: nothing may be there.
    Name,
    /// Write a file: below a folder this run made, or a file it made and is still the same file.
    Write,
    /// Make a folder: below a folder this run made, or that folder itself, made again.
    Folder,
    /// Take away a file, a link or a folder: a folder this run made, or below one.
    Remove,
    /// One end of a rename: below a folder this run made, or a file it made, and neither end
    /// holding a root.
    Rename,
}

/// A path as the judge resolved it: its deepest part that is there, by its real path, and the
/// names after it that are not there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub there: PathBuf,
    pub absent: Vec<OsString>,
}

impl Resolved {
    /// The whole path, the absent names joined on.
    pub fn whole(&self) -> PathBuf {
        self.absent
            .iter()
            .fold(self.there.clone(), |path, name| path.join(name))
    }
}

/// How deep a chain of links is followed before the judge refuses it, as a system's own limit.
const LINKS: usize = 40;

fn refused(why: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, why.into())
}

/// Why `at`, which is there or cannot be told absent, is no place to act: it cannot be resolved.
fn unresolved(at: &Path, failed: &io::Error) -> io::Error {
    refused(format!(
        "{} cannot be resolved ({failed}), and a place that cannot be is no place to act",
        at.display()
    ))
}

/// Whether `said`, a real path as Windows says it, is where it keeps a file that was deleted
/// while a program still had it open: `$Extend\$Deleted` at the root of its volume.
fn kept_as_deleted(said: &str) -> bool {
    let mut parts = said.strip_prefix(r"\\?\").unwrap_or(said).split('\\');
    parts
        .next()
        .is_some_and(|volume| volume.ends_with(':') || volume.starts_with("Volume{"))
        && parts
            .next()
            .is_some_and(|name| name.eq_ignore_ascii_case("$Extend"))
        && parts
            .next()
            .is_some_and(|name| name.eq_ignore_ascii_case("$Deleted"))
        && parts.next().is_some_and(|name| !name.is_empty())
}

/// The real path of `path`, with Windows' `\\?\` taken off.
pub(crate) fn real(path: &Path) -> io::Result<PathBuf> {
    let found = path.canonicalize()?;
    let said = found.to_string_lossy();
    // The file was there to be opened and was deleted before the system said where it is: its
    // name leads nowhere now.
    if cfg!(windows) && kept_as_deleted(&said) {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{} was deleted as it was looked at", path.display()),
        ));
    }
    Ok(match said.strip_prefix(r"\\?\") {
        Some(plain) if !plain.starts_with("UNC\\") => PathBuf::from(plain),
        _ => found,
    })
}

/// How often [`resolve`] asks again of a name that others are making or taking as it looks.
const ASKED_AGAIN: usize = 16;

/// How long [`resolve`] asks again of a name that answers as one being deleted does. By time and
/// not by a count: a loaded machine can keep a deleter off its processor between its deletion and
/// its close for longer than any few asks take (16 were not enough on Windows' runner).
const BEING_DELETED: Duration = Duration::from_secs(1);

/// Whether `failed` may be no more than a deletion under way, and is to be asked again: Windows
/// answers "access denied" of a name until its deleter's last handle is closed. Waits the moment
/// before the next ask; `since` is when the first such answer came. A name still denied after
/// [`BEING_DELETED`] is one that is denied.
fn being_deleted(failed: &io::Error, since: &mut Option<Instant>) -> bool {
    let again = cfg!(windows)
        && failed.kind() == io::ErrorKind::PermissionDenied
        && since.get_or_insert_with(Instant::now).elapsed() < BEING_DELETED;
    if again {
        std::thread::sleep(Duration::from_millis(1));
    }
    again
}

/// Every way `path` resolves: one, or more where a link on the way leads nowhere (its own name,
/// and where it points). An error where a name of the absent part is `..`, where a link chain is
/// too deep, or where a part cannot be read for any reason but its absence.
pub fn resolve(path: &Path) -> io::Result<Vec<Resolved>> {
    resolve_within(path, 0)
}

fn resolve_within(path: &Path, depth: usize) -> io::Result<Vec<Resolved>> {
    if depth > LINKS {
        return Err(refused(format!(
            "{} leads through more links than a system follows",
            path.display()
        )));
    }
    let path = std::path::absolute(path)?;
    let mut absent: Vec<OsString> = Vec::new();
    let mut at = path.clone();
    // How often a name that came to be between the two looks below is asked of again.
    let mut asked_again = 0;
    let mut denied_since = None;
    loop {
        match real(&at) {
            Ok(there) => {
                absent.reverse();
                // A name below a file is no place, whatever the system calls its absence (Windows
                // says a path through a file is not found).
                if !absent.is_empty() && !there.is_dir() {
                    return Err(refused(format!(
                        "{} is a file, and {} is no place below it",
                        there.display(),
                        path.display()
                    )));
                }
                return Ok(vec![Resolved { there, absent }]);
            }
            Err(failed) if failed.kind() == io::ErrorKind::NotFound => {}
            // Asked again, and refused where it is still denied: a place that is.
            Err(failed) if being_deleted(&failed, &mut denied_since) => continue,
            Err(failed) => return Err(unresolved(&at, &failed)),
        }
        match fs::symlink_metadata(&at) {
            Ok(found) if found.file_type().is_symlink() => {
                // A link that leads nowhere: its own name, and where it points.
                let parent = at.parent().unwrap_or(&at).to_path_buf();
                let name = at.file_name().map(OsString::from).unwrap_or_default();
                let mut rest = absent.clone();
                rest.reverse();
                let mut ways = Vec::new();
                for mut own in resolve_within(&parent, depth + 1)? {
                    own.absent.push(name.clone());
                    own.absent.extend(rest.iter().cloned());
                    ways.push(own);
                }
                let target = fs::read_link(&at)?;
                let target = if target.is_absolute() {
                    target
                } else {
                    parent.join(target)
                };
                let target = rest.iter().fold(target, |path, name| path.join(name));
                ways.extend(resolve_within(&target, depth + 1)?);
                return Ok(ways);
            }
            // Made since it was asked for above (SQLite's `-wal`, beside a store another
            // window opens): asked again, and refused where it still has no real path.
            Ok(_) if asked_again < ASKED_AGAIN => {
                asked_again += 1;
                continue;
            }
            Ok(_) => {
                return Err(refused(format!(
                    "{} is there and cannot be resolved",
                    at.display()
                )))
            }
            Err(failed) if failed.kind() == io::ErrorKind::NotFound => {}
            Err(failed) if being_deleted(&failed, &mut denied_since) => continue,
            Err(failed) => {
                return Err(refused(format!(
                    "{} cannot be read ({failed})",
                    at.display()
                )))
            }
        }
        let name = match at.components().next_back() {
            Some(Component::Normal(name)) => name.to_os_string(),
            Some(Component::CurDir) => OsString::new(),
            Some(Component::ParentDir) => {
                return Err(refused(format!(
                    "{} leads up out of the folder it names",
                    path.display()
                )))
            }
            _ => {
                return Err(refused(format!(
                    "{} has no part that is there",
                    path.display()
                )))
            }
        };
        if !name.is_empty() {
            absent.push(name);
        }
        at = match at.parent() {
            Some(parent) => parent.to_path_buf(),
            None => {
                return Err(refused(format!(
                    "{} has no part that is there",
                    path.display()
                )))
            }
        };
    }
}

/// Whether names are compared in any case below `folder`, a folder that is there: as its volume
/// compares them, read by whether another spelling of a name of it leads to the same file; the
/// platform's default (any case on a Mac and on Windows) where no name of it has a letter.
pub fn any_case_at(folder: &Path) -> bool {
    let mut at = folder.to_path_buf();
    while let Some(name) = at.file_name().and_then(|name| name.to_str()) {
        let other: String = name
            .chars()
            .map(|letter| {
                if letter.is_lowercase() {
                    letter.to_uppercase().next().unwrap_or(letter)
                } else {
                    letter.to_lowercase().next().unwrap_or(letter)
                }
            })
            .collect();
        if other != name {
            let spelled = at.with_file_name(other);
            return same_file_or_default(
                super::identity::of_path(&at),
                super::identity::of_path(&spelled),
            );
        }
        match at.parent() {
            Some(parent) => at = parent.to_path_buf(),
            None => break,
        }
    }
    cfg!(any(windows, target_os = "macos"))
}

/// What the probe of a volume's case says, from the identity of a name and of its other
/// spelling: the same file is a volume that compares names in any case, another file or a
/// spelling that leads nowhere is one that does not. A probe that failed for another reason says
/// nothing, and reads as the platform's default, never as a case-sensitive volume (T-2086 N8: a
/// refused listing read as case-sensitive let `.CODEX` through on a Mac).
fn same_file_or_default<T: PartialEq>(one: io::Result<T>, other: io::Result<T>) -> bool {
    match (one, other) {
        (Ok(one), Ok(other)) => one == other,
        (Ok(_), Err(failed)) if failed.kind() == io::ErrorKind::NotFound => false,
        _ => cfg!(any(windows, target_os = "macos")),
    }
}

/// The names of `path`, each folded where `any_case`.
fn names(path: &Path, any_case: bool) -> Vec<String> {
    path.components()
        .map(|part| {
            let name = part.as_os_str().to_string_lossy();
            if any_case {
                name.to_lowercase()
            } else {
                name.into_owned()
            }
        })
        .collect()
}

/// Whether `inner` is `outer` or below it, by whole names, in any case where `any_case`.
pub fn within(inner: &Path, outer: &Path, any_case: bool) -> bool {
    let (inner, outer) = (names(inner, any_case), names(outer, any_case));
    inner.len() >= outer.len() && inner[..outer.len()] == outer[..]
}

/// A part of a path that is there, by its identity, and the names that lead from it to the path
/// the chain was made of (none where it is the path itself).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub id: String,
    pub tail: Vec<OsString>,
}

/// Whether `ours` begins with `theirs`, name by name, in any case where `any_case`.
fn begins_with(ours: &[OsString], theirs: &[OsString], any_case: bool) -> bool {
    let fold = |name: &OsString| {
        let name = name.to_string_lossy();
        if any_case {
            name.to_lowercase()
        } else {
            name.into_owned()
        }
    };
    ours.len() >= theirs.len()
        && ours
            .iter()
            .zip(theirs)
            .all(|(one, other)| fold(one) == fold(other))
}

/// The identity of every part of `path` that is there, from the deepest to the root, each with
/// the names below it (K3, N7): the file system's own word for a place, which two spellings of
/// one folder share (`/Users/Shared` and `/System/Volumes/Data/Users/Shared`; an admin share or a
/// mapped network drive on Windows). The first link is the deepest part that can be reached, so a
/// `path` that is not there yet is judged by its nearest ancestor that is, and a part that
/// cannot be reached (a drive that is not there, a folder the account cannot enter, a server's
/// bare name) is passed over as an absent one is: it has no identity to add, and the text of
/// the path is judged without it. `NotFound` where no part can be reached at all; an error where a
/// name is `..`, or where a part above one that was reached cannot be read.
pub fn chain(path: &Path) -> io::Result<Vec<Link>> {
    climb(path, false, None)
}

/// What a protected root stands for: the identity of its deepest part that is there, and the
/// names after it; none where no part of it can be reached (a store that is not there, or whose
/// drive is not there, has no other spelling to guard: it is judged by its text alone). Refused,
/// in its own words, where the store is there and cannot be read. It stops at that part: the
/// parts above it are the place's to be asked of, never the root's.
pub fn key_of(root: &Path) -> io::Result<Option<Link>> {
    Ok(store_chain(root, true)?.and_then(|links| links.into_iter().next()))
}

/// [`chain`] of a protected root, with [`key_of`]'s words and rule for what cannot be reached.
fn store_chain(root: &Path, deepest_only: bool) -> io::Result<Option<Vec<Link>>> {
    match climb(root, deepest_only, Some(root)) {
        Ok(links) => Ok(Some(links)),
        Err(failed) if failed.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(failed) => Err(failed),
    }
}

/// Whether `kind` says a name is not there, or cannot be one on this file system.
fn is_absence(kind: io::ErrorKind) -> bool {
    matches!(
        kind,
        io::ErrorKind::NotFound
            | io::ErrorKind::NotADirectory
            | io::ErrorKind::InvalidFilename
            | io::ErrorKind::InvalidInput
    )
}

/// [`chain`], or only its first link where `deepest_only`; `store` is the protected root it is
/// the chain of, where it is one, whose part that cannot be read refuses.
fn climb(path: &Path, deepest_only: bool, store: Option<&Path>) -> io::Result<Vec<Link>> {
    let path = std::path::absolute(path)?;
    let mut links = Vec::new();
    let mut tail: Vec<OsString> = Vec::new();
    let mut at = path.clone();
    loop {
        match super::identity::of_path(&at) {
            Ok(id) => links.push(Link {
                id,
                tail: tail.iter().rev().cloned().collect(),
            }),
            Err(failed) if links.is_empty() && is_absence(failed.kind()) => {}
            // A part of a place that cannot be reached is passed over, as an absent one.
            Err(_) if links.is_empty() && store.is_none() => {}
            Err(failed) => {
                return Err(match store {
                    Some(store) => refused(format!(
                        "the store {} is there and cannot be read ({failed}), so nothing can be judged against it",
                        store.display()
                    )),
                    None => unresolved(&at, &failed),
                })
            }
        }
        if deepest_only && !links.is_empty() {
            break;
        }
        match at.components().next_back() {
            Some(Component::Normal(name)) => tail.push(name.to_os_string()),
            Some(Component::ParentDir) => {
                return Err(refused(format!(
                    "{} leads up out of the folder it names",
                    path.display()
                )))
            }
            _ => {}
        }
        match at.parent() {
            Some(parent) => at = parent.to_path_buf(),
            None => break,
        }
    }
    if links.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{} has no part that can be reached", path.display()),
        ));
    }
    Ok(links)
}

/// Whether the place `chain` was made of is the place `outer` stands for, or inside it, by
/// identity: some part of it is `outer`'s deepest part that is there, and the names below that
/// part begin with the names `outer` has that are not there.
pub fn inside_by_identity(chain: &[Link], outer: &Link, any_case: bool) -> bool {
    chain
        .iter()
        .any(|link| link.id == outer.id && begins_with(&link.tail, &outer.tail, any_case))
}

/// What the run made, as the judge asks it: a folder, or a file and its identity.
pub trait Registry {
    /// Whether `real` is a folder this run made.
    fn is_made_folder(&self, real: &Path, any_case: bool) -> bool;
    /// Whether `real` is below a folder this run made.
    fn is_below_made(&self, real: &Path, any_case: bool) -> bool;
    /// Whether `real` is a file this run made and is still the same file.
    fn is_made_file(&self, real: &Path, any_case: bool) -> bool;
}

/// A registry that grounds every place: [`judge_with`] on it is the protected roots' half of a
/// judgement alone, for a removal of a folder no run of this process made (a sweep's).
pub struct Grounded;

impl Registry for Grounded {
    fn is_made_folder(&self, _: &Path, _: bool) -> bool {
        true
    }
    fn is_below_made(&self, _: &Path, _: bool) -> bool {
        true
    }
    fn is_made_file(&self, _: &Path, _: bool) -> bool {
        true
    }
}

/// Every protected root as the judge holds it: where it resolves, and as it is spelled.
fn resolved_roots(protected: &[PathBuf]) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for root in protected {
        // A root that cannot be resolved is held as spelled, and as nothing less.
        match resolve(root) {
            Ok(found) => roots.extend(found.iter().map(Resolved::whole)),
            Err(_) => roots.push(std::path::absolute(root).unwrap_or_else(|_| root.clone())),
        }
        roots.push(std::path::absolute(root).unwrap_or_else(|_| root.clone()));
    }
    roots
}

/// What each of `roots` stands for by identity (the same order; none for one that is not there):
/// refused where a store that is there cannot be read.
fn root_keys(roots: &[PathBuf]) -> io::Result<Vec<Option<Link>>> {
    roots.iter().map(|root| key_of(root)).collect()
}

/// The root `place` is, or is inside, by its text or by identity (N7: another spelling of a
/// store is the store).
pub(crate) fn inside_root<'a>(
    place: &Path,
    roots: &'a [PathBuf],
    keys: &[Option<Link>],
    any_case: bool,
) -> io::Result<Option<&'a PathBuf>> {
    let parts = chain(place)?;
    Ok(roots.iter().zip(keys).find_map(|(root, key)| {
        (within(place, root, any_case)
            || key
                .as_ref()
                .is_some_and(|key| inside_by_identity(&parts, key, any_case)))
        .then_some(root)
    }))
}

/// The root that is `place`, or is inside it, by its text or by identity: refused where a store
/// that is there cannot be read.
fn holds_root<'a>(
    place: &Path,
    roots: &'a [PathBuf],
    any_case: bool,
) -> io::Result<Option<&'a PathBuf>> {
    let key = chain(place)?.into_iter().next();
    for root in roots {
        if within(root, place, any_case) {
            return Ok(Some(root));
        }
        if let (Some(key), Some(parts)) = (&key, store_chain(root, false)?) {
            if inside_by_identity(&parts, key, any_case) {
                return Ok(Some(root));
            }
        }
    }
    Ok(None)
}

/// The tree check of a removal, alone: refused where a protected root resolves to `path` (by its
/// own name, where it is a link) or inside it. For the renewal's record, which lies inside a
/// store and is taken whole: the judge's inside check cannot be asked of it, but the tree it
/// takes must hold no root (T-2002 finding 3).
pub fn tree_holds_no_root(path: &Path, protected: &[PathBuf]) -> io::Result<()> {
    let last_is_link = fs::symlink_metadata(path).is_ok_and(|found| found.file_type().is_symlink());
    let ways = if last_is_link {
        let parent = path.parent().unwrap_or(path);
        let name = path.file_name().map(OsString::from).unwrap_or_default();
        let mut ways = resolve(parent)?;
        for way in &mut ways {
            way.absent.push(name.clone());
        }
        ways
    } else {
        resolve(path)?
    };
    let any_case = ways.first().is_some_and(|way| any_case_at(&way.there));
    let roots = resolved_roots(protected);
    for way in &ways {
        let place = way.whole();
        if let Some(root) = holds_root(&place, &roots, any_case)? {
            return Err(refused(format!(
                "{} holds {}, a store of a harness or of the account, which no run takes away",
                place.display(),
                root.display()
            )));
        }
    }
    Ok(())
}

/// Judges `path` for `act`, with the roots `protected` (as spelled) and what the run made
/// (`made`): the place resolved, the one to act on, or why not.
pub fn judge_with(
    path: &Path,
    act: Act,
    protected: &[PathBuf],
    made: &dyn Registry,
) -> io::Result<PathBuf> {
    let last_is_link = fs::symlink_metadata(path).is_ok_and(|found| found.file_type().is_symlink());
    // A removal takes a link itself, and so does a rename (it moves the link, or replaces it,
    // and writes nothing through it): it is judged by its own name.
    let ways = if matches!(act, Act::Remove | Act::Rename) && last_is_link {
        let parent = path.parent().unwrap_or(path);
        let name = path.file_name().map(OsString::from).unwrap_or_default();
        let mut ways = resolve(parent)?;
        for way in &mut ways {
            way.absent.push(name.clone());
        }
        ways
    } else {
        resolve(path)?
    };
    if last_is_link && !matches!(act, Act::Remove | Act::Rename | Act::Allocate) {
        return Err(refused(format!(
            "{} is a link, and a write goes through a link to what it leads to",
            path.display()
        )));
    }
    let any_case = ways.first().is_some_and(|way| any_case_at(&way.there));
    let roots = resolved_roots(protected);
    let keys = root_keys(&roots)?;
    for way in &ways {
        let place = way.whole();
        if let Some(root) = inside_root(&place, &roots, &keys, any_case)? {
            return Err(refused(format!(
                "{} is inside {}, a store of a harness or of the account, which no run writes",
                place.display(),
                root.display()
            )));
        }
        if matches!(act, Act::Remove | Act::Rename) {
            if let Some(root) = holds_root(&place, &roots, any_case)? {
                return Err(refused(format!(
                    "{} holds {}, a store of a harness or of the account, which no run takes away or moves",
                    place.display(),
                    root.display()
                )));
            }
        }
    }
    let place = ways
        .first()
        .map(Resolved::whole)
        .ok_or_else(|| refused(format!("{} resolves nowhere", path.display())))?;
    let grounded = |place: &Path| match act {
        Act::Allocate => true,
        Act::Name => fs::symlink_metadata(path).is_err(),
        Act::Write | Act::Rename => {
            made.is_below_made(place, any_case) || made.is_made_file(place, any_case)
        }
        Act::Folder => made.is_below_made(place, any_case) || made.is_made_folder(place, any_case),
        Act::Remove => made.is_made_folder(place, any_case) || made.is_below_made(place, any_case),
    };
    if !ways.iter().all(|way| grounded(&way.whole())) {
        return Err(refused(match act {
            Act::Name => format!(
                "{} is there already: a run makes the file or folder a caller names new and never writes over one, so name another",
                path.display()
            ),
            Act::Remove => format!(
                "{} is no folder this run made and is below none",
                place.display()
            ),
            _ => format!(
                "{} is below no folder this run made, so it is another run's, a person's, or nobody's",
                place.display()
            ),
        }));
    }
    Ok(place)
}

#[cfg(test)]
mod deleted_open_tests {
    use super::*;

    #[test]
    fn where_windows_keeps_a_deleted_file_that_is_still_open_is_no_name_of_it() {
        for kept in [
            r"C:\$Extend\$Deleted\0009000000154F8F06BE319A",
            r"\\?\Volume{8a5d1f3c-0000-0000-0000-100000000000}\$Extend\$Deleted\00090000",
            r"d:\$extend\$deleted\0009",
        ] {
            assert!(kept_as_deleted(kept), "{kept}");
        }
        for a_name in [
            r"C:\run\$Extend\$Deleted\0009",
            r"C:\$Extend\$Deleted",
            r"C:\$Extend\$Quota\0009",
            r"C:\Users\Public\h-1\cli\sessions.db-shm",
            "/run/$Extend/$Deleted/0009",
        ] {
            assert!(!kept_as_deleted(a_name), "{a_name}");
        }
    }

    /// SQLite deletes a `-shm` while another window opens it. The system had opened it for the
    /// judge by then, and Windows says of a file deleted and still open that it is under
    /// `$Extend\$Deleted`: the judge took that for its place, and refused the run's own store.
    #[cfg(windows)]
    #[test]
    fn a_file_deleted_as_it_is_judged_is_not_refused_for_where_windows_keeps_it() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let run = super::super::made("deleted-open-").unwrap();
        let file = run.path().join("sessions.db-shm");
        let stop = AtomicBool::new(false);
        let mut refusals = Vec::new();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    // Held open while it is deleted, as a window's SQLite holds it. A name
                    // that could not be made or taken this time round is the next round's.
                    let held = fs::File::create(&file);
                    let _ = fs::remove_file(&file);
                    drop(held);
                }
            });
            for _ in 0..1_500 {
                if let Err(refused) = super::super::judge(&file, Act::Write) {
                    refusals.push(refused.to_string());
                }
            }
            stop.store(true, Ordering::Relaxed);
        });
        assert!(
            refusals.is_empty(),
            "{} of 1500 refused, the first: {:?}",
            refusals.len(),
            refusals.first()
        );
    }
}

#[cfg(test)]
mod case_probe_tests {
    use super::*;

    #[test]
    fn a_case_probe_that_failed_reads_as_the_platforms_default_and_one_that_found_nothing_as_case_sensitive(
    ) {
        let default = cfg!(any(windows, target_os = "macos"));
        let denied = || Err(io::Error::from(io::ErrorKind::PermissionDenied));
        let missing = || Err(io::Error::from(io::ErrorKind::NotFound));
        assert!(same_file_or_default(Ok(1), Ok(1)));
        assert!(!same_file_or_default(Ok(1), Ok(2)));
        assert!(!same_file_or_default(Ok(1), missing()));
        assert_eq!(same_file_or_default(Ok(1), denied()), default);
        assert_eq!(same_file_or_default(denied(), Ok(1)), default);
        assert_eq!(same_file_or_default::<u8>(denied(), denied()), default);
    }
}
