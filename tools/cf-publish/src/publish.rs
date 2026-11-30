//! `release publish`, the tag's workflow: makes the versioned release from the files built, and
//! nothing else. It never touches a feed: moving a feed is a separate operation, always run from
//! main's publisher on the release as GitHub holds it ([`crate::offer`]), so nothing here can
//! strand an installed app, and running it again finishes it.
//!
//! `dir` holds what the workflow's jobs built (the files of
//! [`ReleaseAssets`](crate::assets::ReleaseAssets)), notes.txt, and the SHA256SUMS of those files
//! with its signature, which the signing job made ([`sums`](crate::sums)). It runs only for the
//! push of a version tag (`cli` holds that guard).
//!
//! **The plan, which reads and writes nothing.** The files built are there; SHA256SUMS is the one
//! signed, and lists the files built; the archive holds what the apps that read the bridge need
//! where this release is a bridge; the built latest.json is valid and agrees with the signature
//! and archive built; and a public release that exists is whole: it holds exactly the files
//! built, each at the identity of the file built. **A public release is never changed**: one that
//! lacks a file or holds another is refused before any write.
//!
//! It keeps no record of reads (its own writes would move one): what it holds its release to is
//! the folder it built, every file of it and no other.
//!
//! **Carrying it out.** None yet: a draft is made, filled, held file by file to the files built
//! (by the identity the API gives, read through the API by the asset's id where the listing gives
//! no digest), and published. A draft a run that died left is emptied and filled again, being
//! nobody's. The release is read again, public, whole and equal to the files built.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::Path;

use serde_json::json;

use crate::api::{Api, Release};
use crate::archive::{Inspected, Verified};
use crate::assets::{missing_from_bundle, name_of, on_disk, ReleaseAssets};
use crate::digest::sha256_hex;
use crate::failure::Failure;
use crate::gh::{Gh, Runner};
use crate::manifest::Manifest;
use crate::prove::{prove_built_archive, Public};
use crate::rule::{minimum_problems, Offer};
use crate::sums::{signed_sums, SIGNATURE, SUMS};
use crate::valid::{document_problems, signature_of};
use crate::version::Version;

/// What was done to the versioned release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReleaseDone {
    /// None was there: a draft was made, filled, and published.
    Created,
    /// A draft a run that died left was emptied, filled again and published.
    Remade,
    /// A public release that held exactly the files built.
    Kept,
}

impl fmt::Display for ReleaseDone {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            ReleaseDone::Created => "created",
            ReleaseDone::Remade => "remade",
            ReleaseDone::Kept => "kept",
        })
    }
}

/// What a run did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Published {
    pub version: Version,
    pub release: ReleaseDone,
}

/// What is published, and from where.
pub struct Publication<'a> {
    /// The folder the jobs built the release into.
    pub dir: &'a Path,
    /// `v<version>`.
    pub tag: &'a str,
    /// `<owner>/<repo>`.
    pub repo: &'a str,
    pub manifest: &'a Manifest,
    /// The minisign key line SHA256SUMS and the archive must verify under.
    pub key: &'a str,
}

/// What a publication is done through, so that the tests stand in for them.
pub struct Means<'a> {
    /// GitHub.
    pub gh: &'a dyn Gh,
    /// The members of an archive, as `tar -t` lists them.
    pub members: &'a dyn Fn(&Path) -> Result<Vec<String>, Failure>,
    /// Where each call, and what a run decides, is said.
    pub log: &'a dyn Fn(&str),
}

/// Every remote object this publisher can write for a release: the one versioned release and the
/// files it holds, and nothing else. The executor writes through this, and `release describe`
/// prints it, so what is described is what is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Writes {
    /// The tag of the versioned release.
    pub release: String,
    /// The files it holds, in the order they are uploaded: paths in the built folder.
    pub files: Vec<String>,
}

impl Writes {
    /// What publishing `version` writes.
    pub fn of(version: &Version) -> Self {
        let assets = ReleaseAssets::of(version);
        let mut files: Vec<String> = assets
            .all()
            .iter()
            .map(|path| (*path).to_string())
            .collect();
        files.extend([SUMS.to_string(), SIGNATURE.to_string()]);
        Self {
            release: format!("v{version}"),
            files,
        }
    }

    /// As JSON, the form CI keeps and the promotion gate reads: the releases written, the feeds
    /// moved (none), the branches written (none).
    pub fn describe(&self) -> serde_json::Value {
        json!({
            "releases": [self.release],
            "files": self.files.iter().map(|file| name_of(file)).collect::<Vec<_>>(),
            "feeds": [],
            "branches": [],
        })
    }
}

/// The text of the release's page: its notes, and where each file is for whom.
fn page_of(notes: &str, version: &Version) -> String {
    [
        notes.trim_end_matches('\n'),
        "",
        "**Downloads.** macOS on Apple silicon: the DMG, signed with a Developer ID",
        "and notarized by Apple. Windows x64: the installer (`-setup.exe`), or the",
        "portable exe (`-portable.exe`), one file you run from anywhere: its first",
        "start unpacks its `cf` into",
        "`%LOCALAPPDATA%\\dev.ngvoicu.consensflow\\portable-runtime`. Its data stays in your user",
        "folder either way. Neither Windows file is code-signed, so Windows shows its",
        "unknown-publisher warning. The Mac app updates itself through",
        &format!(
            "ConsensFlow → Check for Updates on the {} channel.",
            if version.is_prerelease() {
                "Alpha"
            } else {
                "Stable"
            }
        ),
        "",
    ]
    .join("\n")
}

/// The identity of each file built, by the name it has in the release.
fn built_identities(dir: &Path, writes: &Writes) -> Result<BTreeMap<String, String>, Failure> {
    let mut found = BTreeMap::new();
    for path in &writes.files {
        let bytes = fs::read(on_disk(dir, path))
            .map_err(|cause| Failure::new(format!("could not read {path}: {cause}")))?;
        found.insert(name_of(path).to_string(), sha256_hex(&bytes));
    }
    Ok(found)
}

/// What differs between the release as GitHub holds it and the files built: each file held to the
/// identity of the file built (the API's listed digest, or the hash of the bytes it gives by id),
/// and no file but those.
fn differences(
    api: &Api,
    release: &Release,
    built: &BTreeMap<String, String>,
) -> Result<Vec<String>, Failure> {
    let mut wrong = Vec::new();
    for (name, wanted) in built {
        match release.asset(name) {
            None => wrong.push(format!("{name} is not in the release")),
            Some(asset) => {
                if asset
                    .state
                    .as_deref()
                    .is_some_and(|state| state != "uploaded")
                {
                    wrong.push(format!("{name} is not fully uploaded"));
                } else if api.digest_of(asset)? != *wanted {
                    wrong.push(format!("{name} is not the one built"));
                }
            }
        }
    }
    for asset in &release.assets {
        if !built.contains_key(&asset.name) {
            wrong.push(format!("{} is no file of this release", asset.name));
        }
    }
    Ok(wrong)
}

/// The release read again from the API, held to what was built: it is public, it holds each file
/// built under its name, of its size and its digest, `latest.json` with the very bytes built, and no
/// other file. A tag's publication claims only what this read saw, so it is made after the last
/// public read: a file removed or replaced meanwhile is named here.
fn held_as_built(dir: &Path, api: &Api, version: &Version) -> Result<(), Failure> {
    let writes = Writes::of(version);
    let built = built_identities(dir, &writes)?;
    let tag = writes.release.clone();
    let release = api
        .releases()?
        .of(&tag)?
        .cloned()
        .ok_or_else(|| Failure::new(format!("the release {tag} is gone")))?;
    let mut wrong = differences(api, &release, &built)?;
    if release.draft {
        wrong.push("the release is a draft, which no app sees".to_string());
    }
    let metadata = ReleaseAssets::of(version).metadata;
    for path in &writes.files {
        let name = name_of(path);
        let Some(asset) = release.asset(name) else {
            continue;
        };
        let bytes = fs::read(on_disk(dir, path))
            .map_err(|cause| Failure::new(format!("could not read {path}: {cause}")))?;
        match asset.size {
            None => wrong.push(format!(
                "{name}: the API gives no size for it, so it cannot be held to the {} bytes built",
                bytes.len()
            )),
            Some(size) if size != bytes.len() as u64 => wrong.push(format!(
                "{name} is {size} bytes, not the {} built",
                bytes.len()
            )),
            Some(_) => {}
        }
        if name == metadata && api.bytes(asset)? != bytes {
            wrong.push(format!("{name} does not hold the bytes built"));
        }
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(Failure::new(format!(
            "the release {tag} does not hold what was built:\n- {}",
            wrong.join("\n- ")
        )))
    }
}

/// A tag's own proof of its publication, after `publish_release`: the archive this run built
/// downloads from its release's address, asked for three ways; then the release, read again from
/// the API after that last public read, holds every file built. What is expected of both comes
/// from the folder the run built and signed, the archive verified under the update key; nothing
/// read over the network chooses it.
pub fn prove_published(
    dir: &Path,
    api: &Api,
    public: &Public,
    version: &Version,
) -> Result<(), Failure> {
    let assets = ReleaseAssets::of(version);
    let read = |path: &str| {
        fs::read(on_disk(dir, path))
            .map_err(|cause| Failure::new(format!("could not read {path}: {cause}")))
    };
    let (latest, signature, bytes) = (
        read(&assets.metadata)?,
        read(&assets.signature)?,
        read(&assets.archive)?,
    );
    let key = public
        .key
        .as_deref()
        .ok_or_else(|| Failure::new("a proof needs the update key"))?;
    let inspected = Inspected::of(key, &signature, &bytes);
    let file = name_of(&assets.archive);
    let built = inspected
        .verified(&latest, &format!("v{version}"), file)
        .ok_or_else(|| {
            Failure::new(format!(
                "the archive built does not verify:\n- {}",
                inspected.problems(&latest, file).join("\n- ")
            ))
        })?;
    prove_built_archive(public, &built).map_err(|failure| {
        Failure::new(format!(
            "the release {version} was published, and its archive failed its proof: {failure}"
        ))
    })?;
    held_as_built(dir, api, version).map_err(|failure| {
        Failure::new(format!(
            "the release {version} was published, and its last read failed: {failure}"
        ))
    })
}

/// The files of a release as built, for the check of its Mac archive and its document.
pub struct Built<'a> {
    pub version: &'a Version,
    pub repo: &'a str,
    /// The minisign key line the archive's signature must verify under.
    pub key: &'a str,
    pub latest: &'a [u8],
    /// The `.sig` file built beside the archive.
    pub signature: &'a [u8],
    pub archive: &'a [u8],
    /// The manifest the macOS minimum the document declares is held to, as every path holds it.
    pub manifest: &'a Manifest,
    /// The archive's members, as `tar -t` lists them.
    pub members: &'a [String],
}

/// What is wrong with the Mac archive and the latest.json built for it: the document as the app
/// requires it (naming this release's own archive), carrying its signature, the signature
/// verifying the archive's bytes under the update key, the archive the native bundle an installed
/// app takes, and the Mac it needs (arm64, and no later macOS than the document declares). The
/// archive that verified comes with them where nothing is wrong with it. The tag's publisher makes
/// this check, and so does the trial that builds the artifacts (`release check-archive`), so that
/// a tag is not spent on an archive the plan would refuse.
pub fn archive_problems(built: &Built) -> (Vec<String>, Option<Verified>) {
    let Built {
        version,
        repo,
        key,
        latest,
        signature,
        archive,
        manifest,
        members,
    } = *built;
    let assets = ReleaseAssets::of(version);
    let mut problems: Vec<String> = document_problems(latest, repo, None, Some(version))
        .into_iter()
        .map(|problem| format!("this release's latest.json: {problem}"))
        .collect();
    if signature_of(latest).as_deref().map(str::trim)
        != Some(String::from_utf8_lossy(signature).trim())
    {
        problems.push("this release's latest.json does not carry the signature built".to_string());
    }
    let inspected = Inspected::of(key, signature, archive);
    if let Some(why) = inspected.signature_refusal() {
        problems.push(format!(
            "the archive built does not verify under the update key: {why}"
        ));
    }
    let missing = missing_from_bundle(members);
    if !missing.is_empty() {
        problems.push(format!(
            "the archive is not the bundle an installed app takes: it lacks {}",
            missing.join(", ")
        ));
    }
    problems.extend(inspected.bundle_problems(latest));
    // The minimum by the rule every path asks (`retained::problems`, the offer, the freeze): from
    // its channel's bridge on a release declares it, and it is held to the bridges' ceiling.
    problems.extend(
        minimum_problems(&Offer::of(version, manifest), manifest, latest)
            .into_iter()
            .map(|problem| format!("this release's latest.json: {problem}")),
    );
    let verified = problems
        .is_empty()
        .then(|| inspected.verified(latest, &format!("v{version}"), name_of(&assets.archive)))
        .flatten();
    (problems, verified)
}

/// The release as the plan reads it: what is wrong with the files built, before anything is
/// written.
fn plan_of(publication: &Publication, means: &Means, version: &Version) -> Result<(), Failure> {
    let Publication { dir, repo, key, .. } = *publication;
    let assets = ReleaseAssets::of(version);
    for path in assets.all().into_iter().chain(["notes.txt"]) {
        let size = fs::metadata(on_disk(dir, path)).map_or(0, |found| found.len());
        if size == 0 {
            return Err(Failure::new(format!("missing {path}")));
        }
    }
    signed_sums(dir, version, key)?;
    let latest = fs::read(on_disk(dir, &assets.metadata))
        .map_err(|cause| Failure::new(format!("could not read {}: {cause}", assets.metadata)))?;
    let signature = fs::read(on_disk(dir, &assets.signature)).unwrap_or_default();
    let members = (means.members)(&on_disk(dir, &assets.archive))?;
    let archive = fs::read(on_disk(dir, &assets.archive)).unwrap_or_default();
    let (problems, _) = archive_problems(&Built {
        version,
        repo,
        key,
        latest: &latest,
        signature: &signature,
        archive: &archive,
        manifest: publication.manifest,
        members: &members,
    });
    if problems.is_empty() {
        Ok(())
    } else {
        Err(Failure::new(format!(
            "{version} may not be published, and nothing was written:\n- {}",
            problems.join("\n- ")
        )))
    }
}

/// Publishes the release `publication.tag` built in `publication.dir`. Resolves to what was
/// done; fails, with nothing written, when the plan has a problem.
pub fn publish_release(publication: &Publication, means: &Means) -> Result<Published, Failure> {
    let Publication { dir, tag, repo, .. } = *publication;
    if !tag
        .strip_prefix('v')
        .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
    {
        return Err(Failure::new(format!("{tag} is not a version tag")));
    }
    let version = Version::parse(&tag[1..])?;
    let writes = Writes::of(&version);
    plan_of(publication, means, &version)?;
    let built = built_identities(dir, &writes)?;
    let runner = Runner::new(means.gh, dir, means.log);
    let api = Api::unrecorded(runner, repo);
    let existing = api.releases()?.of(tag)?.cloned();
    if let Some(release) = existing.as_ref().filter(|release| !release.draft) {
        let wrong = differences(&api, release, &built)?;
        if !wrong.is_empty() {
            return Err(Failure::new(format!(
                "the public release {tag} does not hold exactly the files built here, and a public release is never changed: delete the release if it was a mistake, and run again:\n- {}",
                wrong.join("\n- ")
            )));
        }
        return Ok(Published {
            version,
            release: ReleaseDone::Kept,
        });
    }
    let notes = fs::read(on_disk(dir, "notes.txt"))
        .map_err(|cause| Failure::new(format!("could not read notes.txt: {cause}")))?;
    let body = page_of(&String::from_utf8_lossy(&notes), &version);
    fs::write(dir.join("body.md"), body.as_bytes())
        .map_err(|cause| Failure::new(format!("could not write body.md: {cause}")))?;
    let made = existing.is_none();
    let draft = match existing {
        Some(draft) => draft,
        None => {
            let title = format!("ConsensFlow {version}");
            let mut args = vec!["create", tag, "--draft", "--verify-tag"];
            args.extend(["--title", &title, "--notes-file", "body.md"]);
            if version.is_prerelease() {
                args.push("--prerelease");
            }
            api.release(&args, &format!("making the release {tag}"))?;
            Release {
                id: 0,
                tag: tag.to_string(),
                draft: true,
                prerelease: version.is_prerelease(),
                title,
                body: String::new(),
                assets: Vec::new(),
            }
        }
    };
    for asset in &draft.assets {
        api.release(
            &["delete-asset", tag, asset.name.as_str(), "--yes"],
            &format!("emptying the draft {tag}"),
        )?;
    }
    let mut args = vec!["upload", tag];
    let paths: Vec<&str> = writes.files.iter().map(String::as_str).collect();
    args.extend(&paths);
    api.release(&args, &format!("filling the release {tag}"))?;
    let filled =
        api.releases()?.of(tag)?.cloned().ok_or_else(|| {
            Failure::new(format!("the release {tag} is gone after it was filled"))
        })?;
    let wrong = differences(&api, &filled, &built)?;
    if !wrong.is_empty() {
        return Err(Failure::new(format!(
            "the draft {tag} does not hold the files built here: nothing is public, run it again:\n- {}",
            wrong.join("\n- ")
        )));
    }
    api.release(
        &["edit", tag, "--draft=false"],
        &format!("publishing the release {tag}"),
    )?;
    let public =
        api.releases()?.of(tag)?.cloned().ok_or_else(|| {
            Failure::new(format!("the release {tag} is gone after it was published"))
        })?;
    let mut wrong = differences(&api, &public, &built)?;
    if public.draft {
        wrong.push("the release is still a draft, which no app sees".to_string());
    }
    if !wrong.is_empty() {
        return Err(Failure::new(format!(
            "the release {tag} does not hold the files built here:\n- {}",
            wrong.join("\n- ")
        )));
    }
    Ok(Published {
        version,
        release: if made {
            ReleaseDone::Created
        } else {
            ReleaseDone::Remade
        },
    })
}
