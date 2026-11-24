//! A release the clients still read, held to what they need of it. The old feeds name releases
//! made long ago, and `init` starts the new feeds from two of them: neither is ever published by
//! this publisher, so nothing else would find that one cannot be installed. For each such release
//! (public, as its feed names it):
//!
//! - its `latest.json` is a document the app takes ([`document_problems`]): a publication date,
//!   an archive address of this repository, a signature;
//! - the signature in it is the text of the archive's `.sig` file;
//! - the archive's bytes, read by id from the API (held to the listed digest), verify under the
//!   update key: a retained archive that was replaced by other bytes of the same size fails here;
//! - every file a client downloads is there: the Mac archive and its signature, the DMG, and the
//!   Windows installer and portable exe the Windows page sends people to.

use crate::api::{Api, Releases};
use crate::assets::{name_of, ReleaseAssets};
use crate::failure::Failure;
use crate::valid::{document_problems, release_problems, signature_problems};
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
    for path in assets.all() {
        let name = name_of(path);
        if !release.has(name) {
            found.push(format!("the retained release {tag} holds no {name}"));
        }
    }
    let (Some(latest), Some(archive), Some(signature)) = (
        release.asset(&assets.metadata),
        release.asset(name_of(&assets.archive)),
        release.asset(name_of(&assets.signature)),
    ) else {
        return Ok(found);
    };
    let latest = api.bytes(latest)?;
    found.extend(
        document_problems(&latest, api.repo(), None, Some(&version))
            .into_iter()
            .map(|problem| format!("{tag}'s latest.json: {problem}")),
    );
    let signature = api.bytes(signature)?;
    found.extend(release_problems(&latest, release, Some(&signature)));
    let bytes = api.bytes(archive)?;
    found.extend(signature_problems(
        key,
        &signature,
        &bytes,
        name_of(&assets.archive),
    ));
    Ok(found)
}
