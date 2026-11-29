//! The update archive, `ConsensFlow_<version>_aarch64.app.tar.gz`: the file
//! installed apps download and unpack. It is read here without being unpacked
//! (nothing of it is ever written to disk) and must be the bundle the release
//! built: the same paths, each the same kind of entry with the same mode, size
//! and bytes (see [`tree`]), and nothing in it that unpacking could use against
//! the machine: a path outside `ConsensFlow.app`, a path twice, a link, a device.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, BufReader, Read};
use std::path::Path;

use flate2::read::GzDecoder;
use tar::Archive;

use super::bundle::Bundle;
use super::info::{self, Info};
use super::macho;
use super::tree::{self, Entry, Kind, Tree, TreeError, PERMISSION_BITS, ROOT};
use crate::version::{self, VersionError};

/// The bundle's `Info.plist` inside the archive.
const INFO_PLIST: &str = "ConsensFlow.app/Contents/Info.plist";

/// The most of an `Info.plist` that is read into memory: an archive that holds a
/// larger one has not an app's.
const INFO_PLIST_LIMIT: u64 = 1 << 20;

/// The most of one Mach-O file that is read whole.
const MACHO_LIMIT: u64 = 1 << 30;

/// An archive the release will not publish.
#[derive(Debug, thiserror::Error)]
pub enum ArchiveError {
    #[error("could not read archive: {0}")]
    Unreadable(String),
    #[error("archive filename must be a safe, versioned .app.tar.gz asset")]
    Filename,
    #[error("archive filename must be {0}: the feed's darwin-aarch64 entry names that file and no other")]
    NotCanonical(String),
    #[error("archive safety/content check failed: {0}")]
    Check(#[from] Finding),
    #[error(transparent)]
    Version(#[from] VersionError),
    #[error("archive packaged version does not match the bundle")]
    VersionMismatch,
    #[error("the archive needs macOS {needs} ({because}), and tauri.conf.json states {configured}: the feed would declare a floor below what the artifact needs, and a Mac below {needs} would be offered an app it cannot open")]
    Needs {
        needs: String,
        because: String,
        configured: String,
    },
    #[error("the archive's macOS minimum cannot be read: {0}")]
    FloorUnreadable(String),
    #[error("{0} has no arm64 slice: the feed's darwin-aarch64 entry is for Apple silicon, and a Mac could not open it")]
    NotArm64(String),
    #[error("the {whose} Info.plist names macOS {found} (LSMinimumSystemVersion), and tauri.conf.json states {configured}: the feed would declare a floor the artifact does not have")]
    Floor {
        whose: &'static str,
        found: String,
        configured: String,
    },
}

/// Whether two system versions are the same numbers (`13.5` is `13.5.0`).
fn same_system(left: &str, right: &str) -> bool {
    let numbers = |text: &str| -> Option<[u64; 3]> {
        let parts: Vec<u64> = text
            .split('.')
            .map(|part| part.parse().ok())
            .collect::<Option<_>>()?;
        (parts.len() <= 3).then(|| [0, 1, 2].map(|at| parts.get(at).copied().unwrap_or(0)))
    };
    matches!((numbers(left), numbers(right)), (Some(a), Some(b)) if a == b)
}

/// What the check of the archive and the bundle found.
#[derive(Debug, thiserror::Error)]
pub enum Finding {
    #[error(transparent)]
    Bundle(#[from] TreeError),
    #[error("could not read the archive: {0}")]
    Unreadable(#[from] io::Error),
    #[error("the update archive contains an unsafe path: {0}")]
    UnsafePath(String),
    #[error("the update archive contains a duplicate path: {0}")]
    Duplicate(String),
    #[error("the update archive contains a symlink or hard link: {0}")]
    Link(String),
    #[error("the update archive contains a special entry: {0}")]
    Special(String),
    #[error("the update archive has no ConsensFlow.app root")]
    NoRoot,
    #[error("the update archive has no readable ConsensFlow.app/Contents/Info.plist")]
    NoInfo,
    #[error("the archive has no readable packaged version")]
    NoVersion,
    #[error("the archive content manifest does not match the supplied bundle: {0}")]
    Mismatch(String),
}

/// Holds the archive at `archive` to the `bundle` it was made from, and answers
/// its file name, the name of the asset the feed's URL ends with.
///
/// The archive must not be empty, must be named for the bundle's version, must
/// hold the bundle and nothing else, must say in its own `Info.plist` the
/// version of the bundle, and every Mach-O file in it must hold an arm64 slice.
pub fn inspect(
    archive: &Path,
    bundle: &Bundle,
    configured_minimum: &str,
) -> Result<String, ArchiveError> {
    let size = fs::metadata(archive)
        .map_err(|cause| unreadable(archive, &cause))?
        .len();
    if size == 0 {
        return Err(ArchiveError::Unreadable("archive is empty".into()));
    }
    let asset = asset_name(archive, &bundle.version)?;

    let expected = tree::of_bundle(&bundle.path).map_err(Finding::from)?;
    let found = scan(archive)?;
    if !found.tree.contains_key(ROOT) {
        return Err(Finding::NoRoot.into());
    }
    let info = found
        .info
        .as_deref()
        .and_then(Info::parse)
        .ok_or(Finding::NoInfo)?;
    let packaged = info.text(info::VERSION).ok_or(Finding::NoVersion)?;
    version::canonical("archived bundle version", packaged)?;
    if packaged != bundle.version {
        return Err(ArchiveError::VersionMismatch);
    }
    // The floor the feed declares is the artifact's own: the bundle's and the archive's
    // `Info.plist` must say what the configuration says.
    for (whose, found) in [
        ("archive's", info.text(info::MINIMUM)),
        ("bundle's", bundle.minimum.as_deref()),
    ] {
        match found {
            Some(found) if same_system(found, configured_minimum) => {}
            other => {
                return Err(ArchiveError::Floor {
                    whose,
                    found: other.unwrap_or("nothing").to_string(),
                    configured: configured_minimum.to_string(),
                })
            }
        }
    }
    // The feed holds one platform, darwin-aarch64: every program of the bundle must run on it.
    if let Some(name) = found.without_arm64.first() {
        return Err(ArchiveError::NotArm64(name.clone()));
    }
    needs(&info, &found.macho, configured_minimum)?;
    if let Some(difference) = tree::first_difference(&expected, &found.tree) {
        return Err(Finding::Mismatch(difference).into());
    }
    Ok(asset)
}

/// The macOS the archive needs is the highest of what its `Info.plist` says (the general key and
/// each architecture's) and what each Mach-O file in it declares; the document may not declare
/// less, whatever the configuration says.
fn needs(
    info: &Info,
    machos: &[(String, macho::Version)],
    configured_minimum: &str,
) -> Result<(), ArchiveError> {
    let mut parts: Vec<(String, macho::Version)> = machos.to_vec();
    let mut named = |what: String, text: &str| -> Result<(), ArchiveError> {
        let version = macho::parse(text).ok_or_else(|| {
            ArchiveError::FloorUnreadable(format!("{what} is {text:?}, which is no system version"))
        })?;
        parts.push((what, version));
        Ok(())
    };
    if let Some(text) = info.text(info::MINIMUM) {
        named(format!("Info.plist {}", info::MINIMUM), text)?;
    }
    for (architecture, text) in info
        .by_architecture()
        .map_err(ArchiveError::FloorUnreadable)?
    {
        named(
            format!(
                "Info.plist {} {architecture}",
                info::MINIMUM_BY_ARCHITECTURE
            ),
            &text,
        )?;
    }
    let highest = parts
        .iter()
        .map(|(_, version)| *version)
        .max()
        .unwrap_or([0, 0, 0]);
    let configured = macho::parse(configured_minimum).ok_or_else(|| {
        ArchiveError::FloorUnreadable(format!(
            "the configuration's {configured_minimum:?} is no system version"
        ))
    })?;
    if highest > configured {
        return Err(ArchiveError::Needs {
            needs: macho::text(highest),
            because: parts
                .iter()
                .filter(|(_, version)| *version == highest)
                .map(|(what, _)| what.as_str())
                .collect::<Vec<_>>()
                .join(", "),
            configured: configured_minimum.to_string(),
        });
    }
    Ok(())
}

fn unreadable(path: &Path, cause: &io::Error) -> ArchiveError {
    ArchiveError::Unreadable(format!("{}: {cause}", path.display()))
}

/// The file's name, if it is one a release asset can have: letters, digits,
/// `.`, `_` and `-`, ending in `.app.tar.gz`, and naming the version.
fn asset_name(archive: &Path, version: &str) -> Result<String, ArchiveError> {
    let name = archive.file_name().and_then(OsStr::to_str).unwrap_or("");
    let safe = !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'));
    if safe && name.ends_with(".app.tar.gz") && name.contains(version) {
        // The one platform the feed holds is Apple silicon, and the tag's check takes the archive of
        // a release by this name alone.
        let canonical = format!("ConsensFlow_{version}_aarch64.app.tar.gz");
        if name == canonical {
            Ok(name.to_string())
        } else {
            Err(ArchiveError::NotCanonical(canonical))
        }
    } else {
        Err(ArchiveError::Filename)
    }
}

/// What an archive holds: its tree, and the bytes of its `Info.plist`.
struct Scan {
    tree: Tree,
    info: Option<Vec<u8>>,
    /// The macOS minimum each Mach-O file of the archive declares.
    macho: Vec<(String, macho::Version)>,
    /// The Mach-O files that hold no arm64 slice.
    without_arm64: Vec<String>,
}

/// Reads the archive from its first entry to its last.
fn scan(path: &Path) -> Result<Scan, Finding> {
    let file = File::open(path)?;
    let mut archive = Archive::new(GzDecoder::new(BufReader::new(file)));
    let mut scan = Scan {
        tree: Tree::new(),
        info: None,
        macho: Vec::new(),
        without_arm64: Vec::new(),
    };
    for entry in archive.entries()? {
        scan.add(&mut entry?)?;
    }
    Ok(scan)
}

impl Scan {
    /// Adds the entry the archive is at: its path, what it is, and its mode.
    fn add<R: Read>(&mut self, entry: &mut tar::Entry<'_, R>) -> Result<(), Finding> {
        let raw = entry.path_bytes().into_owned();
        let Some(name) = std::str::from_utf8(&raw).ok().and_then(inside_root) else {
            return Err(Finding::UnsafePath(
                String::from_utf8_lossy(&raw).into_owned(),
            ));
        };
        if self.tree.contains_key(&name) {
            return Err(Finding::Duplicate(name));
        }
        let kind = entry.header().entry_type();
        if kind.is_symlink() || kind.is_hard_link() {
            return Err(Finding::Link(name));
        }
        let mode = entry.header().mode()? & PERMISSION_BITS;
        let kind = if kind.is_dir() {
            Kind::Dir
        } else if kind.is_file() {
            let (size, sha256) = self.digest(&name, entry)?;
            Kind::File { size, sha256 }
        } else {
            return Err(Finding::Special(name));
        };
        self.tree.insert(name, Entry { kind, mode });
        Ok(())
    }

    /// The size and the SHA-256 of a file's bytes, keeping them if it is the `Info.plist`.
    fn digest<R: Read>(
        &mut self,
        name: &str,
        entry: &mut tar::Entry<'_, R>,
    ) -> Result<(u64, String), Finding> {
        if name != INFO_PLIST || entry.size() > INFO_PLIST_LIMIT {
            // A Mach-O is read whole, for the macOS it needs; any other file only hashed.
            let size = entry.size();
            let mut head = [0u8; 4];
            let mut filled = 0;
            while filled < 4 {
                match entry.read(&mut head[filled..])? {
                    0 => break,
                    read => filled += read,
                }
            }
            let mut rest = head[..filled].chain(&mut *entry);
            if filled == 4 && macho::looks_like_macho(&head) {
                let unreadable = |why: String| {
                    Finding::Unreadable(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("{name}: {why}"),
                    ))
                };
                if size > MACHO_LIMIT {
                    return Err(unreadable("it is too large to read".to_string()));
                }
                let mut bytes = Vec::new();
                rest.read_to_end(&mut bytes)?;
                if let Some(found) = macho::read(&bytes).map_err(unreadable)? {
                    if !found.arm64 {
                        self.without_arm64.push(name.to_string());
                    }
                    if let Some(version) = found.minimum {
                        self.macho.push((name.to_string(), version));
                    }
                }
                return Ok(tree::digest(&mut bytes.as_slice())?);
            }
            return Ok(tree::digest(&mut rest)?);
        }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes)?;
        let digested = tree::digest(&mut bytes.as_slice())?;
        self.info = Some(bytes);
        Ok(digested)
    }
}

/// The name `raw` gives an entry inside the archive, if it is a path that stays
/// under [`ROOT`]: not absolute, no `..`, and starting at the root. Slashes
/// after the last name, empty names and `.` names are no part of it
/// (`./ConsensFlow.app//Contents/` is `ConsensFlow.app/Contents`).
fn inside_root(raw: &str) -> Option<String> {
    if raw.starts_with('/') {
        return None;
    }
    let parts: Vec<&str> = raw
        .trim_end_matches('/')
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if parts.first() != Some(&ROOT) || parts.contains(&"..") {
        return None;
    }
    Some(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_under_the_root_is_named_as_the_archive_means_it() {
        for (raw, name) in [
            ("ConsensFlow.app", "ConsensFlow.app"),
            ("ConsensFlow.app/", "ConsensFlow.app"),
            ("ConsensFlow.app//", "ConsensFlow.app"),
            (
                "ConsensFlow.app/Contents/Info.plist",
                "ConsensFlow.app/Contents/Info.plist",
            ),
            ("./ConsensFlow.app/Contents/", "ConsensFlow.app/Contents"),
            (
                "ConsensFlow.app//Contents/./MacOS",
                "ConsensFlow.app/Contents/MacOS",
            ),
            (
                "ConsensFlow.app/Contents/..hidden",
                "ConsensFlow.app/Contents/..hidden",
            ),
            ("ConsensFlow.app/a b/ü", "ConsensFlow.app/a b/ü"),
        ] {
            assert_eq!(inside_root(raw).as_deref(), Some(name), "{raw:?}");
        }
    }

    #[test]
    fn a_path_that_leaves_the_root_or_never_was_under_it_is_unsafe() {
        for raw in [
            "",
            ".",
            "./",
            "/",
            "..",
            "../evil.txt",
            "/tmp/cf-evil.txt",
            "//ConsensFlow.app/Contents",
            "/ConsensFlow.app",
            "ConsensFlow.app/..",
            "ConsensFlow.app/../evil",
            "ConsensFlow.app/Contents/../../evil",
            "ConsensFlow.app/../ConsensFlow.app",
            "Other.app/Contents",
            "consensflow.app",
            "ConsensFlow.app.evil/x",
            "Contents/Info.plist",
            "evil/ConsensFlow.app",
            "../ConsensFlow.app",
        ] {
            assert_eq!(inside_root(raw), None, "{raw:?}");
        }
    }

    #[test]
    fn a_filename_is_a_safe_asset_name_that_ends_as_an_app_archive_and_names_the_version() {
        let accepted = |path: &str| asset_name(Path::new(path), "3.0.0-alpha.99").is_ok();
        assert!(accepted("ConsensFlow_3.0.0-alpha.99_aarch64.app.tar.gz"));
        // The version's name is not the canonical one: said apart ([`ArchiveError::NotCanonical`]),
        // and a name without the version is no versioned asset at all.
        assert!(!accepted("3.0.0-alpha.99.app.tar.gz"));
        for path in [
            "ConsensFlow-latest.app.tar.gz",
            "ConsensFlow_3.0.0-alpha.98_aarch64.app.tar.gz",
        ] {
            assert!(
                matches!(
                    asset_name(Path::new(path), "3.0.0-alpha.99"),
                    Err(ArchiveError::Filename)
                ),
                "{path}"
            );
        }
        assert!(matches!(
            asset_name(Path::new("x-3.0.0-alpha.99.app.tar.gz"), "3.0.0-alpha.99"),
            Err(ArchiveError::NotCanonical(_))
        ));
        // The asset is the file's name, not the path to it.
        assert_eq!(
            asset_name(
                Path::new("/some/where/ConsensFlow_3.0.0-alpha.99_aarch64.app.tar.gz"),
                "3.0.0-alpha.99"
            )
            .unwrap(),
            "ConsensFlow_3.0.0-alpha.99_aarch64.app.tar.gz"
        );
        // The version, its ending, and the letters a name may have.
        assert!(!accepted("ConsensFlow-latest.app.tar.gz"));
        assert!(!accepted("ConsensFlow_3.0.0-alpha.98_aarch64.app.tar.gz"));
        assert!(!accepted("ConsensFlow_3.0.0-alpha.99_aarch64.tar.gz"));
        assert!(!accepted("ConsensFlow_3.0.0-alpha.99_aarch64.app.tgz"));
        assert!(!accepted("ConsensFlow 3.0.0-alpha.99.app.tar.gz"));
        assert!(!accepted("ConsensFlow_3.0.0-alpha.99_é.app.tar.gz"));
        assert!(!accepted("ConsensFlow_3.0.0-alpha.99;rm.app.tar.gz"));
        assert!(!accepted(""));
        assert!(!accepted("/"));
    }
}
