//! A release the clients still read, held to what they need of it. The old feeds name releases
//! made long ago, and `init` starts the new feeds from two of them: neither is ever published by
//! this publisher, so nothing else would find that one cannot be installed. For each such release
//! (public, as its feed names it):
//!
//! - its `latest.json` is a document the app takes ([`document_problems`]): a publication date,
//!   an archive address of this repository, a signature;
//! - it names the release's own archive, at its address, and the signature in it is the text of
//!   that archive's `.sig` file;
//! - the bytes of that archive, read by id from the API (held to the listed digest), verify under
//!   the update key: a retained archive that was replaced by other bytes of the same size fails
//!   here;
//! - every file a client downloads is there and is not empty: the Mac archive and its signature, the
//!   DMG, and the Windows installer and portable exe the Windows page sends people to.

use crate::api::{Api, Releases};
use crate::assets::{name_of, ReleaseAssets};
use crate::failure::Failure;
use crate::valid::{archive_url_of, document_problems, release_problems, signature_problems};
use crate::version::Version;

/// What is wrong with the public release `tag` as a retained release: every problem, as a
/// sentence; none where clients can use it.
pub fn problems(
    api: &Api,
    releases: &Releases,
    tag: &str,
    key: &str,
) -> Result<Vec<String>, Failure> {
    let Some(release) = releases.public(tag)? else {
        return Ok(vec![format!("the retained release {tag} is not public")]);
    };
    let version = tag
        .strip_prefix('v')
        .and_then(|text| Version::parse(text).ok());
    let Some(version) = version else {
        return Ok(vec![format!("{tag} is not a version tag")]);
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
        return Ok(found);
    };
    let latest = api.bytes(latest)?;
    found.extend(
        document_problems(&latest, api.repo(), None, Some(&version))
            .into_iter()
            .map(|problem| format!("{tag}'s latest.json: {problem}")),
    );
    // The archive is the release's own, the file its version gives; the document names that
    // address, the one the Mac downloads, and does not choose which file is verified.
    let archive_file = crate::prove::archive_name(&version);
    let address = format!(
        "https://github.com/{}/releases/download/{tag}/{archive_file}",
        api.repo()
    );
    match archive_url_of(&latest) {
        None => {
            found.push(format!("{tag}'s latest.json names no archive"));
            return Ok(found);
        }
        Some(url) if url != address => {
            found.push(format!(
                "{tag}'s latest.json names {url}, which is not the archive of that release, {address}"
            ));
            return Ok(found);
        }
        Some(_) => {}
    }
    let (Some(archive), Some(signature)) = (
        release.asset(&archive_file),
        release.asset(&format!("{archive_file}.sig")),
    ) else {
        // `release_problems` names what is missing.
        found.extend(release_problems(&latest, release, None));
        return Ok(found);
    };
    if archive.size == Some(0) {
        found.push(format!("the archive {archive_file} of {tag} is empty"));
    }
    let signature = api.bytes(signature)?;
    found.extend(release_problems(&latest, release, Some(&signature)));
    let bytes = api.bytes(archive)?;
    found.extend(signature_problems(key, &signature, &bytes, &archive_file));
    Ok(found)
}
