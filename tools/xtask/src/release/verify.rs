//! `cargo xtask release verify X.Y.Z[-alpha.N]`: what a published release is, its
//! files read through `gh`, and the step `release alpha` and `release promote` end
//! with once their release is offered. It writes nothing but a folder of its own,
//! which it removes.
//!
//! It holds the release to what T-862 checked by hand on 3.0.6-alpha.3:
//!
//! 1. every file against the release's `SHA256SUMS`: each of its rows is as the
//!    release writes it (`cf_publish::sums::listed_in`, the publisher's own rule),
//!    each file it lists is in the release and hashes as listed, and the release
//!    holds no file it does not list but `SHA256SUMS` itself and `SHA256SUMS.sig`,
//!    the list's own signature, which the list cannot name;
//! 2. `SHA256SUMS.sig` under the public key pinned in `app/src-tauri/tauri.conf.json`
//!    **at the release's tag**, as the installers check a release's sums and
//!    cf-publish checks the one it publishes: the list's signature and the trusted
//!    comment's both, the comment naming the release's
//!    `ConsensFlow_<version>_SHA256SUMS`. A release holds one at all: the
//!    installers take nothing of a release whose sums is not signed;
//! 3. the update archive's `.sig` against the public key pinned in
//!    `app/src-tauri/tauri.conf.json` **at the release's tag** (what an app of that
//!    version carries), the file's signature and the trusted comment's both, by the
//!    publisher's own check (`cf_publish::sums::check_archive_signature`, on the
//!    crate Tauri's updater verifies with); and, once the archive verified, as a
//!    control that a copy of it with one byte changed is refused, so that a check
//!    which accepts anything is told;
//! 4. the feeds, by the publisher's prover, `cf-publish feeds prove --tag
//!    v<version>`: every public address serves what the API holds, each feed the
//!    release is offered on names it or a later authentic release, and its archive
//!    downloads as the bytes that verified. This command reads no feed of its own.
//!    It hands the prover the name and SHA-256 of every file it checked
//!    (`--held`), which holds the release to them file for file: the archive the
//!    public serves is the one verified here, or the command fails.
//!
//! Every problem found is said, not the first alone: a release that does not verify
//! is refused with all of them. A `SHA256SUMS` with rows that do not read is said
//! row by row, and no file is held to it: the files are checked against a list
//! that reads. A release that cannot be read at all (no such release, no
//! `SHA256SUMS`, a tag nobody has) is refused as it is.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Read};
use std::path::Path;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use cf_publish::digest::hex;
use cf_publish::sums::{
    check_archive_signature, check_signature as check_signed_sums, listed_in, signed_name,
    SIGNATURE, SUMS,
};
use cf_publish::version::Version;
use minisign_verify::{PublicKey, Signature};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{refused, Error, Release, REPOSITORY};
use crate::dispatch::Failure;
use crate::process::Invocation;

/// Where the updater's public key is pinned.
const CONF: &str = "app/src-tauri/tauri.conf.json";

/// What a published release was found to be.
#[derive(Debug, Default)]
pub(super) struct Report {
    /// What held, as sentences.
    pub held: Vec<String>,
    /// What did not, as sentences.
    pub problems: Vec<String>,
    /// Every file downloaded, by name, with the SHA-256 of its bytes as hashed here.
    pub files: BTreeMap<String, String>,
}

/// The version `release <verb>` (`verify`, `offer`) was given: one, a canonical one.
pub(super) fn version_of(args: &[OsString], verb: &str) -> Result<String, Failure> {
    let mut version = None;
    for word in args {
        match word.to_str() {
            Some(text) if version.is_none() && !text.starts_with('-') => {
                version = Some(text.to_owned());
            }
            _ => {
                return Err(Failure::Usage(format!(
                    "release {verb} does not take {}",
                    word.to_string_lossy()
                )))
            }
        }
    }
    let version = version.ok_or_else(|| {
        Failure::Usage(format!(
            "release {verb} takes the version to {verb}, X.Y.Z or X.Y.Z-alpha.N"
        ))
    })?;
    cf_release::version::canonical("the version", &version)
        .map_err(|cause| Failure::Usage(cause.to_string()))?;
    Ok(version)
}

/// `release verify`: what the release held to, or why it does not verify. The feeds are
/// the prover's: its verdict is one more line of the report.
pub(super) fn release(release: &mut Release, version: &str) -> Result<String, Error> {
    let mut report = release.verify(version)?;
    let tag = format!("v{version}");
    match release.prove_files(version, &report.files)? {
        Ok(proved) => report
            .held
            .push(format!("cf-publish feeds prove --tag {tag}: {proved}")),
        Err(why) => report.problems.push(format!(
            "cf-publish feeds prove --tag {tag} does not hold: {why}"
        )),
    }
    if !report.problems.is_empty() {
        return Err(refused(does_not_verify(version, &report.problems)));
    }
    let lines: String = report
        .held
        .iter()
        .map(|line| format!("  {line}\n"))
        .collect();
    Ok(format!(
        "release verify: v{version} on {REPOSITORY}\n{lines}"
    ))
}

/// What a refusal says of a release with `problems`.
fn does_not_verify(version: &str, problems: &[String]) -> String {
    let plural = if problems.len() == 1 { "" } else { "s" };
    let lines: String = problems
        .iter()
        .map(|problem| format!("\n- {problem}"))
        .collect();
    format!(
        "v{version} does not verify, {} problem{plural}:{lines}",
        problems.len()
    )
}

impl Release<'_> {
    /// Checks the release of `version` as it is published. Every problem is in the
    /// report; what could not be read at all is the error.
    pub(super) fn verify(&mut self, version: &str) -> Result<Report, Error> {
        let tag = format!("v{version}");
        let parent = self
            .root
            .join("app")
            .join("src-tauri")
            .join("target")
            .join("verify");
        let folder = parent.join(&tag);
        // One a run that died left is taken away first.
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).map_err(|source| Error::File {
            action: "make",
            path: folder.clone(),
            source,
        })?;
        let checked = self.verify_in(version, &tag, &folder);
        let removed = fs::remove_dir_all(&folder);
        // The folder that held it, once nothing else is in it.
        let _ = fs::remove_dir(&parent);
        let report = checked?;
        removed.map_err(|source| Error::File {
            action: "remove",
            path: folder,
            source,
        })?;
        Ok(report)
    }

    /// The proof of the feeds for `version`, with the list of the `files` verify checked: written
    /// beside the folder they were downloaded into, given to the prover, and removed.
    fn prove_files(
        &mut self,
        version: &str,
        files: &BTreeMap<String, String>,
    ) -> Result<Result<String, String>, Error> {
        let parent = self
            .root
            .join("app")
            .join("src-tauri")
            .join("target")
            .join("verify");
        // One of this verification's own: another run in the same checkout has its own, so neither
        // is handed the other's files nor fails at removing the other's.
        static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let list = parent.join(format!(
            "v{version}.{}.{}.held",
            std::process::id(),
            COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let text: String = files
            .iter()
            .map(|(name, hash)| format!("{hash}  {name}\n"))
            .collect();
        let failed = |action, source| Error::File {
            action,
            path: list.clone(),
            source,
        };
        fs::create_dir_all(&parent).map_err(|source| failed("make", source))?;
        fs::write(&list, text).map_err(|source| failed("write", source))?;
        let proved = self.prove(Some(version), Some(&list));
        let removed = fs::remove_file(&list);
        // The folder that held it, once nothing else is in it.
        let _ = fs::remove_dir(&parent);
        let proved = proved?;
        removed.map_err(|source| failed("remove", source))?;
        Ok(proved)
    }

    /// The same, with the release's files downloaded into `folder`.
    fn verify_in(&mut self, version: &str, tag: &str, folder: &Path) -> Result<Report, Error> {
        let in_folder = folder.to_string_lossy().into_owned();
        let download = Invocation::new("gh", &self.root).args([
            "release", "download", tag, "--repo", REPOSITORY, "--dir", &in_folder,
        ]);
        let answered = self.system.capture(&download)?;
        if answered.code != 0 {
            return Err(refused(format!(
                "{tag} has no release to download: `gh release download {tag} --repo {REPOSITORY} --dir <the folder>` \
                 ended with status {}: {}",
                answered.code,
                answered.stderr.trim()
            )));
        }
        let names = names_in(folder)?;
        if !names.iter().any(|name| name == "SHA256SUMS") {
            return Err(refused(format!(
                "{tag}'s release has no SHA256SUMS, so no file of it can be checked"
            )));
        }
        let mut report = Report::default();
        for name in &names {
            let hash = sha256_of(&folder.join(name))?;
            report.files.insert(name.clone(), hash);
        }
        self.check_sums(folder, &names, &mut report)?;
        self.check_sums_signature(version, tag, folder, &names, &mut report)?;

        let archive = format!("ConsensFlow_{version}_aarch64.app.tar.gz");
        let signature = format!("{archive}.sig");
        let mut lacking = false;
        for needed in [archive.as_str(), signature.as_str(), "latest.json"] {
            if !names.iter().any(|name| name == needed) {
                report.problems.push(format!(
                    "{needed} is not in the release, and the update needs it"
                ));
                lacking = true;
            }
        }
        if lacking {
            return Ok(report);
        }
        self.check_signature(tag, folder, &archive, &signature, &mut report)?;
        Ok(report)
    }

    /// Every file `SHA256SUMS` lists is in the release and hashes as listed, and
    /// the release holds no file it does not list.
    fn check_sums(
        &mut self,
        folder: &Path,
        names: &[String],
        report: &mut Report,
    ) -> Result<(), Error> {
        let path = folder.join(SUMS);
        let text = fs::read(&path).map_err(|source| Error::File {
            action: "read",
            path,
            source,
        })?;
        let listed = match listed_in(&text) {
            Ok(listed) => listed,
            Err(rows) => {
                // No file can be held to a list that does not read.
                report
                    .problems
                    .extend(rows.into_iter().map(|row| format!("{SUMS} {row}")));
                return Ok(());
            }
        };
        let before = report.problems.len();
        for (name, hash) in &listed {
            if !names.contains(name) {
                report.problems.push(format!(
                    "{name} is listed in SHA256SUMS and is not in the release"
                ));
                continue;
            }
            let got = sha256_of(&folder.join(name))?;
            if got != *hash {
                report.problems.push(format!(
                    "{name} hashes to {got}, and SHA256SUMS lists {hash}"
                ));
            }
        }
        for name in names {
            if name != SUMS && name != SIGNATURE && !listed.contains_key(name) {
                report.problems.push(format!(
                    "{name} is in the release and SHA256SUMS does not list it"
                ));
            }
        }
        if report.problems.len() == before {
            report.held.push(format!(
                "SHA256SUMS lists {} files, each in the release and hashing as listed",
                listed.len()
            ));
        }
        Ok(())
    }

    /// The release's `SHA256SUMS.sig`, which the sums cannot list, under the key
    /// the tag pins, checked the way the installers check it — cf-publish's own
    /// check of the signature, held to every one it publishes: the list's
    /// signature and the trusted comment's both, the comment naming the
    /// release's `ConsensFlow_<version>_SHA256SUMS`. One missing is a release
    /// the installers take nothing of.
    fn check_sums_signature(
        &mut self,
        version: &str,
        tag: &str,
        folder: &Path,
        names: &[String],
        report: &mut Report,
    ) -> Result<(), Error> {
        if !names.iter().any(|name| name == SIGNATURE) {
            // The one release whose tree signs no sums is named by the manifest (3.0.6, cut from
            // 3.0.5's tree): it may lack this signature, and nothing else. The sums themselves are
            // required and compared to the assets (above), as `feeds offer` does.
            let exempt = Version::parse(version).ok().is_some_and(|version| {
                cf_publish::manifest::Manifest::embedded().is_ok_and(|manifest| {
                    cf_publish::version::Channel::ALL
                        .into_iter()
                        .any(|channel| {
                            let bridge = manifest.bridge(channel);
                            !bridge.signed_sums && bridge.version == version
                        })
                })
            });
            if exempt {
                report.held.push(format!(
                    "{SIGNATURE} is not in the release, which the manifest names as cut from a tree that signs no sums; {SUMS} is held to its files all the same"
                ));
            } else {
                report.problems.push(format!(
                    "{SIGNATURE} is not in the release, and the installers need it"
                ));
            }
            return Ok(());
        }
        let text = self.pinned_key_text(tag)?;
        let key = text.lines().nth(1).unwrap_or_default();
        let read = |name: &str| -> Result<Vec<u8>, Error> {
            let path = folder.join(name);
            fs::read(&path).map_err(|source| Error::File {
                action: "read",
                path,
                source,
            })
        };
        let version = Version::parse(version).map_err(|cause| refused(cause.to_string()))?;
        let name = signed_name(&version);
        match check_signed_sums(key, &read(SIGNATURE)?, &read(SUMS)?, &name) {
            Ok(()) => report.held.push(format!(
                "{SIGNATURE} signs {SUMS} under the key {tag}'s tauri.conf.json pins, as {name}"
            )),
            Err(why) => report
                .problems
                .push(format!("{SIGNATURE} does not hold: {why}")),
        }
        Ok(())
    }

    /// The archive's `.sig` against the key the tag's `tauri.conf.json` pins, by the
    /// publisher's own check of an update's signature, and a control that a copy with a
    /// byte changed is refused.
    fn check_signature(
        &mut self,
        tag: &str,
        folder: &Path,
        archive: &str,
        signature: &str,
        report: &mut Report,
    ) -> Result<(), Error> {
        let key_text = self.pinned_key_text(tag)?;
        let key = decoded_key(tag, &key_text)?;
        // Its key line, as the publisher's check takes it.
        let key_line = key_text.lines().nth(1).unwrap_or_default();
        let sig_path = folder.join(signature);
        let sig_text = fs::read_to_string(&sig_path).map_err(|source| Error::File {
            action: "read",
            path: sig_path,
            source,
        })?;
        // Decoded here for what is said of it: the comment it signs.
        let parsed = STANDARD
            .decode(sig_text.trim())
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .ok_or(minisign_verify::Error::InvalidEncoding)
            .and_then(|text| Signature::decode(&text));
        let parsed = match parsed {
            Ok(parsed) => parsed,
            Err(cause) => {
                report
                    .problems
                    .push(format!("{signature} is not a minisign signature: {cause}"));
                return Ok(());
            }
        };
        let path = folder.join(archive);
        let mut bytes = fs::read(&path).map_err(|source| Error::File {
            action: "read",
            path,
            source,
        })?;
        let sig_bytes = sig_text.as_bytes();
        if let Err(cause) = check_archive_signature(key_line, sig_bytes, &bytes) {
            report.problems.push(format!(
                "{archive} does not verify against the key {tag}'s tauri.conf.json pins: {cause}"
            ));
            return Ok(());
        }
        report.held.push(format!(
            "{archive} is signed by the key {tag}'s tauri.conf.json pins ({}): \
             the file and its trusted comment hold, \"{}\"",
            key.untrusted_comment()
                .map(|comment| comment.trim_start_matches("untrusted comment: "))
                .unwrap_or("a key with no comment"),
            parsed.trusted_comment()
        ));
        // The control, once the archive verified: the same check on a copy that is not
        // what was signed. A check that accepts it accepts anything.
        match bytes.first_mut() {
            Some(first) => *first ^= 1,
            None => bytes.push(0),
        }
        if check_archive_signature(key_line, sig_bytes, &bytes).is_ok() {
            report.problems.push(format!(
                "the signature check accepted a copy of {archive} with one byte changed"
            ));
        } else {
            report.held.push(format!(
                "a copy of {archive} with one byte changed is refused"
            ));
        }
        Ok(())
    }

    /// The updater's public key as the tag's `tauri.conf.json` pins it, its text
    /// (the comment's line and the key's): what an app of that version carries.
    /// A tag the checkout lacks is fetched by name first.
    fn pinned_key_text(&mut self, tag: &str) -> Result<String, Error> {
        let spec = format!("{tag}:{CONF}");
        let conf = match self.git(&["show", &spec]) {
            Ok(conf) => conf,
            Err(_) => {
                let reference = format!("refs/tags/{tag}");
                let fetch = format!("+{reference}:{reference}");
                self.git(&["fetch", "-q", "--no-tags", "upstream", &fetch])
                    .map_err(|cause| {
                        refused(format!(
                            "{tag} is not in the checkout, and upstream does not have it either: {cause}"
                        ))
                    })?;
                self.git(&["show", &spec]).map_err(|cause| {
                    refused(format!(
                        "{tag} holds no {CONF} to read the key from: {cause}"
                    ))
                })?
            }
        };
        let unusable =
            |why: String| refused(format!("{CONF} at {tag} pins no usable updater key: {why}"));
        let document: Value =
            serde_json::from_str(&conf).map_err(|cause| unusable(cause.to_string()))?;
        let pinned = document
            .pointer("/plugins/updater/pubkey")
            .and_then(Value::as_str)
            .ok_or_else(|| unusable("plugins.updater.pubkey is not there".to_owned()))?;
        STANDARD
            .decode(pinned.trim())
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .ok_or_else(|| unusable("it is not the base64 of a minisign public key".to_owned()))
    }

    /// The step a release ends with, once the Release run `run` ended green and
    /// `version` is offered and proved: the release is published, so what it finds
    /// is said as that, and never as a reason to run again. The feeds were proved by
    /// the offer just before; this holds the release's files and signatures.
    pub(super) fn verify_published(&mut self, version: &str, run: u64) -> Result<(), Error> {
        let published = format!(
            "release run {run} ended green and {version} is offered, so the release is published"
        );
        let read_by_hand =
            format!("run nothing again: `cargo xtask release verify {version}` checks it again");
        let report = self.verify(version).map_err(|cause| {
            refused(format!(
                "{published}, yet it could not be checked ({cause}); {read_by_hand}"
            ))
        })?;
        if !report.problems.is_empty() {
            return Err(refused(format!(
                "{published}, yet checking it found {}; {read_by_hand}",
                does_not_verify(version, &report.problems)
            )));
        }
        for line in &report.held {
            self.say(&format!("verify: {line}"));
        }
        Ok(())
    }
}

/// The updater's public key of the text `text` the tag `tag` pins, as the key it is.
fn decoded_key(tag: &str, text: &str) -> Result<PublicKey, Error> {
    PublicKey::decode(text).map_err(|cause| {
        refused(format!(
            "{CONF} at {tag} pins no usable updater key: {cause}"
        ))
    })
}

/// The names of the files in `folder`.
fn names_in(folder: &Path) -> Result<Vec<String>, Error> {
    let read = |source: io::Error| Error::File {
        action: "read",
        path: folder.to_path_buf(),
        source,
    };
    let mut names = Vec::new();
    for entry in fs::read_dir(folder).map_err(read)? {
        names.push(
            entry
                .map_err(read)?
                .file_name()
                .to_string_lossy()
                .into_owned(),
        );
    }
    names.sort();
    Ok(names)
}

/// The SHA-256 of the file at `path`, as `sha256sum` writes it.
fn sha256_of(path: &Path) -> Result<String, Error> {
    let fail = |source: io::Error| Error::File {
        action: "read",
        path: path.to_path_buf(),
        source,
    };
    let mut file = fs::File::open(path).map_err(fail)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(fail)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex(&hasher.finalize()))
}
