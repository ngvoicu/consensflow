//! A release as a feed serves it, held to what a client needs of it: the one judge of every
//! release a feed names or is about to name, in every command. The old feeds name releases
//! made long ago, and `init` starts the new feeds from two of them: neither is ever published by
//! this publisher, so nothing else would find that one cannot be installed. For each such release
//! (public, as its feed names it):
//!
//! - its `latest.json` is a document the app takes ([`document_problems`]): a publication date,
//!   an archive address of this repository, a signature;
//! - it names the release's own archive, at its address ([`document_problems`], the one judge of
//!   a document), and the signature in it is the text of that archive's `.sig` file;
//! - the bytes of that archive, read by id from the API (held to the listed digest), verify under
//!   the update key, and its bundle is read: its minimum and that every Mach-O holds arm64
//!   ([`crate::archive`]). A retained archive replaced by other bytes of the same size fails here;
//! - every file a client downloads is there and is not empty: the Mac archive and its signature, the
//!   DMG, and the Windows installer and portable exe the Windows page sends people to.

use std::collections::{BTreeMap, BTreeSet};

use crate::api::{Api, Release, Releases};
use crate::archive::{Inspected, Verified};
use crate::assets::{name_of, ReleaseAssets};
use crate::failure::Failure;
use crate::manifest::Manifest;
use crate::rule::{minimum_problems, Offer};
use crate::valid::{document_problems, release_problems};
use crate::version::Version;

/// What the bytes of the archive of `release` say, read by its id and its `.sig` by theirs, once a
/// run: a later read of them is held by the record, so they are not read again.
pub(crate) fn inspect(
    api: &Api,
    release: &Release,
    key: &str,
    version: &Version,
) -> Result<Option<(Inspected, Vec<u8>)>, Failure> {
    let file = name_of(&ReleaseAssets::of(version).archive).to_string();
    let (Some(archive), Some(signature)) =
        (release.asset(&file), release.asset(&format!("{file}.sig")))
    else {
        return Ok(None);
    };
    let signature_bytes = api.bytes(signature)?;
    if let Some(inspected) = api.inspected(archive.id, signature.id) {
        return Ok(Some((inspected, signature_bytes)));
    }
    let bytes = api.bytes(archive)?;
    let inspected = Inspected::of(key, &signature_bytes, &bytes);
    api.keep_inspected(archive.id, signature.id, &inspected);
    Ok(Some((inspected, signature_bytes)))
}

/// What is wrong with the public release `tag` as a feed serves it: every problem, as a sentence,
/// and the archive where it verified.
pub fn problems(
    api: &Api,
    releases: &Releases,
    tag: &str,
    key: &str,
    manifest: &Manifest,
) -> Result<(Vec<String>, Option<Verified>), Failure> {
    let Some(release) = releases.public(tag)? else {
        return Ok((
            vec![format!("the retained release {tag} is not public")],
            None,
        ));
    };
    let version = tag
        .strip_prefix('v')
        .and_then(|text| Version::parse(text).ok());
    let Some(version) = version else {
        return Ok((vec![format!("{tag} is not a version tag")], None));
    };
    let assets = ReleaseAssets::of(&version);
    let mut found = Vec::new();
    // Every download a client is sent to is there and is not empty: the DMG, the Windows setup
    // and portable exe, the document, and the archive and signature the document names.
    for path in assets.all() {
        let name = name_of(path);
        match release.asset(name) {
            None => found.push(format!("the retained release {tag} holds no {name}")),
            Some(asset) => {
                if asset
                    .state
                    .as_deref()
                    .is_some_and(|state| state != "uploaded")
                {
                    found.push(format!("{name} of {tag} is not fully uploaded"));
                }
                let empty = match asset.size {
                    Some(size) => size == 0,
                    None => api.bytes(asset)?.is_empty(),
                };
                if empty {
                    found.push(format!("the retained release {tag}'s {name} is empty"));
                }
            }
        }
    }
    let Some(latest) = release.asset(&assets.metadata) else {
        return Ok((found, None));
    };
    let latest = api.bytes(latest)?;
    found.extend(
        document_problems(&latest, api.repo(), None, Some(&version))
            .into_iter()
            .map(|problem| format!("{tag}'s latest.json: {problem}")),
    );
    // The macOS minimum, by the rule every path asks: a release from its channel's bridge on carries
    // it, and an older, retained release may lack it (`rule::minimum_problems`).
    found.extend(
        minimum_problems(&Offer::of(&version, manifest), manifest, &latest)
            .into_iter()
            .map(|problem| format!("{tag}'s latest.json: {problem}")),
    );
    // The archive is the release's own, the file its version gives, whatever the document names.
    let file = name_of(&assets.archive).to_string();
    let Some((inspected, signature)) = inspect(api, release, key, &version)? else {
        // `release_problems` names what is missing.
        found.extend(release_problems(&latest, release, None));
        return Ok((found, None));
    };
    found.extend(release_problems(&latest, release, Some(&signature)));
    found.extend(
        inspected
            .problems(&latest, &file)
            .into_iter()
            .map(|problem| format!("{tag}: {problem}")),
    );
    let verified = inspected.verified(&latest, tag, &file);
    Ok((found, verified))
}

/// The judge over every release of `tags`: the problems of all of them, and the archives that
/// verified, by tag.
pub fn all(
    api: &Api,
    releases: &Releases,
    tags: &BTreeSet<String>,
    key: &str,
    manifest: &Manifest,
) -> Result<(Vec<String>, BTreeMap<String, Verified>), Failure> {
    let mut found = Vec::new();
    let mut archives = BTreeMap::new();
    for tag in tags {
        let (problems, verified) = problems(api, releases, tag, key, manifest)?;
        found.extend(problems);
        if let Some(verified) = verified {
            archives.insert(tag.clone(), verified);
        }
    }
    Ok((found, archives))
}
