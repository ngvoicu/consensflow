//! The signature is the second anchor: the one way an archive's digest exists. An archive's bytes
//! are read, verified against the release's own signature under the update key, read as a bundle
//! (the macOS it needs, and that every Mach-O file holds an arm64 slice) and hashed, in one place;
//! what comes out, [`Verified`], is the only thing a proof can be given as an archive's expected
//! digest. No proof takes an archive's digest from a listing or from a second read of the bytes.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::digest::sha256_hex;
use crate::floor::{self, Floor};
use crate::sums::check_archive_signature;

/// An archive whose bytes verified: its release, its file and the SHA-256 of those bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verified {
    tag: String,
    file: String,
    sha256: String,
}

impl Verified {
    pub fn tag(&self) -> &str {
        &self.tag
    }

    pub fn file(&self) -> &str {
        &self.file
    }

    pub fn sha256(&self) -> &str {
        &self.sha256
    }
}

/// What the bytes of an archive said, once: the facts that do not change with the document read
/// beside them.
#[derive(Clone, Debug)]
pub(crate) struct Inspected {
    sha256: String,
    signature: Result<(), String>,
    floor: Result<Floor, String>,
}

impl Inspected {
    /// Reads `bytes` with the signature `signature` (the text of the `.sig` file) under `key`. The
    /// archive is put in a folder of this call's own, made new under the system's temporary
    /// folder, while its bundle is read; that folder and nothing else is removed.
    pub fn of(key: &str, signature: &[u8], bytes: &[u8]) -> Self {
        let floor = with_scratch(|dir| {
            let file = dir.join("archive.tar.gz");
            std::fs::write(&file, bytes)
                .map_err(|cause| format!("could not write {}: {cause}", file.display()))?;
            floor::of_archive(&file).map_err(|failure| failure.to_string())
        });
        Self {
            sha256: sha256_hex(bytes),
            signature: check_archive_signature(key, signature, bytes),
            floor,
        }
    }

    /// What is wrong with this archive, named `file`, under the document `latest`.
    pub fn problems(&self, latest: &[u8], file: &str) -> Vec<String> {
        let mut found = Vec::new();
        if let Err(why) = &self.signature {
            found.push(format!(
                "the signature of {file} does not verify its bytes under the update key: {why}"
            ));
        }
        match &self.floor {
            Ok(floor) => found.extend(floor::problems(latest, floor)),
            Err(why) => found.push(format!("the macOS {file} needs cannot be read: {why}")),
        }
        found
    }

    /// The archive `file` of the release `tag`, where nothing is wrong with it under `latest`.
    pub fn verified(&self, latest: &[u8], tag: &str, file: &str) -> Option<Verified> {
        self.problems(latest, file).is_empty().then(|| Verified {
            tag: tag.to_string(),
            file: file.to_string(),
            sha256: self.sha256.clone(),
        })
    }

    /// Why the signature does not verify the bytes, where it does not.
    pub fn signature_refusal(&self) -> Option<&str> {
        self.signature.as_ref().err().map(String::as_str)
    }

    /// What is wrong with the bundle under `latest`: its architectures and its minimum.
    pub fn bundle_problems(&self, latest: &[u8]) -> Vec<String> {
        match &self.floor {
            Ok(floor) => floor::problems(latest, floor),
            Err(why) => vec![format!("the macOS the archive needs cannot be read: {why}")],
        }
    }
}

/// Runs `read` with a folder made for it alone, new under the system's temporary folder, and
/// removes that folder after: no file of anyone else's is where it writes.
fn with_scratch<T>(read: impl FnOnce(&Path) -> Result<T, String>) -> Result<T, String> {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let root = std::env::temp_dir();
    let dir = (0..1000)
        .find_map(|_| {
            let path = root.join(format!(
                "cf-publish-archive-{}-{}",
                std::process::id(),
                COUNT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir(&path).ok().map(|()| path)
        })
        .ok_or_else(|| format!("could not make a scratch folder in {}", root.display()))?;
    let read = read(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    read
}
