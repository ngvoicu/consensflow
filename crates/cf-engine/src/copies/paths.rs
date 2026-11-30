//! Whether two paths are one place, and whether one lies within another: asked of the system
//! by what is there (its links followed, a spelling in another case the same folder), never by
//! comparing what is written.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Whether `one` and `other` are the same file or folder, as the system has them: false where
/// either is not there.
#[cfg(unix)]
pub(super) fn identical(one: &Path, other: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;

    match (std::fs::metadata(one), std::fs::metadata(other)) {
        (Ok(one), Ok(other)) => one.dev() == other.dev() && one.ino() == other.ino(),
        _ => false,
    }
}

/// As above: Windows' canonical name has each part as the volume holds it, its links, its
/// junctions and its short names resolved.
#[cfg(not(unix))]
pub(super) fn identical(one: &Path, other: &Path) -> bool {
    match (std::fs::canonicalize(one), std::fs::canonicalize(other)) {
        (Ok(one), Ok(other)) => one == other,
        _ => false,
    }
}

/// Where `path` would be: what of it is there, as the system names it, and the rest as written.
/// None where that cannot be told (a link on the way that leads nowhere).
pub(super) fn resolved(path: &Path) -> Option<PathBuf> {
    let mut there = path;
    let mut rest: Vec<OsString> = Vec::new();
    while there.symlink_metadata().is_err() {
        rest.push(there.file_name()?.to_os_string());
        there = there.parent()?;
    }
    let mut at = std::fs::canonicalize(there).ok()?;
    at.extend(rest.iter().rev());
    Some(at)
}

/// Where `place`, a resolved path, lies within `folder`: the rest of it below the folder, empty
/// for the folder itself; none where it lies outside.
pub(super) fn below(place: &Path, folder: &Path) -> Option<PathBuf> {
    place
        .ancestors()
        .find(|above| identical(above, folder))
        .and_then(|above| place.strip_prefix(above).ok())
        .map(Path::to_path_buf)
}

/// Whether what is written at `path` would go into `folder`, or whether that cannot be told.
pub(super) fn would_go_into(path: &Path, folder: &Path) -> bool {
    resolved(path).is_none_or(|place| below(&place, folder).is_some())
}
