//! `feeds prove`: the only final proof. It writes nothing. One proof, made once, against one
//! record ([`crate::record`]): the state is read and judged, every release a feed names is judged
//! as a feed serves it (its archive verified under the update key and hashed), the public
//! addresses are read as an app reads them (no query added, each of the three ways: no
//! `Accept-Encoding`, `identity` and `gzip`) until each serves exactly what the record holds, and
//! then everything in the record is read again. Up to ten minutes for a raw address (twice its
//! cache's lifetime) and five for a release download; anything else at the bound, a 404 on either
//! new address included, is a failure that names the address, what it served and what the API
//! holds.
//!
//! With a release it also holds that each feed the release is offered on names it or a later
//! authentic release, and judges that release too; with the list of files `release verify`
//! checked, it holds the release to it, file for file. Nothing but this module reads a public
//! address to prove, and nothing it reads decides anything.
//!
//! **What the public is held to comes from the record alone.** A feed address must serve the bytes
//! the record holds for it; an archive must download as the digest of the bytes that verified
//! ([`crate::archive::Verified`]). Nothing is asked again here: the one loop is in the command
//! (`cli`).

use std::collections::BTreeSet;

use crate::api::Api;
use crate::archive::Verified;
use crate::failure::Failure;
use crate::manifest::Manifest;
use crate::read::{body, sha256, until, Encoding, Patience};
use crate::retained;
use crate::rule::Offer;
use crate::state::{expected, named, problems, read, Expect, Wait, World};
use crate::version::{Channel, Version};

/// The name and SHA-256 of each file of a release, as `release verify` checked them.
pub type Held = std::collections::BTreeMap<String, String>;

/// Where the public is read, and how long each kind of address is waited on.
#[derive(Clone, Debug)]
pub struct Public {
    /// Where the branch is served: `…/refs/heads/<branch>`.
    pub raw: String,
    /// Where a release's files are downloaded from: `<base>/<tag>/<name>`.
    pub download: String,
    pub raw_patience: Patience,
    pub download_patience: Patience,
    /// The update key the archives of the releases the feeds name are verified under.
    pub key: Option<String>,
}

impl Public {
    /// The addresses of `repo` on GitHub, with the patience the design gives each.
    pub fn of(repo: &str, manifest: &Manifest) -> Self {
        Self {
            raw: format!(
                "https://raw.githubusercontent.com/{repo}/refs/heads/{}",
                manifest.branch
            ),
            download: format!("https://github.com/{repo}/releases/download"),
            raw_patience: Patience::raw(),
            download_patience: Patience::download(),
            key: None,
        }
    }
}

/// What a proof read: how many public reads it made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Proved {
    pub reads: usize,
}

fn describe(served: &[u8]) -> String {
    match named(served) {
        Some(version) => format!("a document naming {version}"),
        None => format!("{} bytes that name no release", served.len()),
    }
}

/// Waits for one address, in one encoding, to serve `want.bytes`.
fn prove_one(
    want: &Expect,
    encoding: Encoding,
    public: &Public,
    reads: &mut usize,
) -> Result<(), String> {
    let patience = match want.wait {
        Wait::Raw => public.raw_patience,
        Wait::Download => public.download_patience,
    };
    let mut count = 0;
    let found = until(
        patience,
        || {
            count += 1;
            body(&want.url, encoding)
        },
        |found| found.as_ref().is_ok_and(|served| *served == want.bytes),
    );
    *reads += count;
    match found {
        Ok(served) if served == want.bytes => Ok(()),
        Ok(served) => Err(format!(
            "{} ({}) serves {}, and the API holds {}",
            want.url,
            encoding.name(),
            describe(&served),
            describe(&want.bytes)
        )),
        Err(refusal) => Err(format!(
            "{} ({}) cannot be read ({}), and the API holds {}",
            want.url,
            encoding.name(),
            refusal.why,
            describe(&want.bytes)
        )),
    }
}

/// Where `archive` is read from, under `download`.
fn url_of(download: &str, archive: &Verified) -> String {
    format!("{download}/{}/{}", archive.tag(), archive.file())
}

/// Waits for one archive, asked for in one way, to download as it verified; `holds` says whose the
/// expectation is.
fn prove_archive(
    archive: &Verified,
    holds: &str,
    encoding: Encoding,
    public: &Public,
    reads: &mut usize,
) -> Result<(), String> {
    let url = url_of(&public.download, archive);
    let wanted = archive.sha256();
    let mut count = 0;
    let found = until(
        public.download_patience,
        || {
            count += 1;
            sha256(&url, encoding)
        },
        |found| found.as_ref().is_ok_and(|hash| hash == wanted),
    );
    *reads += count;
    match found {
        Ok(hash) if hash == wanted => Ok(()),
        Ok(hash) => Err(format!(
            "{url} ({}) downloads as {hash}, and {holds} {wanted} for {} of {}",
            encoding.name(),
            archive.file(),
            archive.tag()
        )),
        Err(refusal) => Err(format!(
            "{url} ({}) cannot be downloaded ({})",
            encoding.name(),
            refusal.why
        )),
    }
}

/// What is wrong with the release `tag` against the list `held` of the files `release verify`
/// checked: it holds each of them at its digest (the archive at the bytes that verified here), and
/// no other file.
fn held_problems(
    api: &Api,
    world: &World,
    tag: &str,
    held: &Held,
    archive: Option<&Verified>,
) -> Result<Vec<String>, Failure> {
    let Some(release) = world.releases.public(tag)? else {
        return Ok(vec![format!("{tag} is not a public release")]);
    };
    let mut found = Vec::new();
    for (name, wanted) in held {
        let Some(asset) = release.asset(name) else {
            found.push(format!(
                "{tag} holds no {name}, which release verify checked"
            ));
            continue;
        };
        let now = match archive.filter(|archive| archive.file() == name) {
            Some(archive) => archive.sha256().to_string(),
            None => api.digest_of(asset)?,
        };
        if now != *wanted {
            found.push(format!(
                "{name} of {tag} is {now} in the API, and the file release verify checked is {wanted}"
            ));
        }
    }
    for asset in &release.assets {
        if !held.contains_key(&asset.name) {
            found.push(format!(
                "{tag} holds {}, which release verify did not check",
                asset.name
            ));
        }
    }
    Ok(found)
}

/// Proves the state, once, against the record of `api`: the invariant, every release a feed
/// names, every public address, and then the last read. With `release`, that release is offered on
/// each feed it serves and is judged too; with `held`, it is held to that list, file for file.
///
/// It is made once. A state that moved under it fails it; only the command `feeds prove` run by
/// itself may make it again, from an empty record.
pub fn prove(
    api: &Api,
    manifest: &Manifest,
    public: &Public,
    release: Option<&Version>,
    held: Option<&Held>,
) -> Result<Proved, Failure> {
    let world = read(api, manifest)?;
    let mut found = problems(&world, manifest, api.repo());
    if let (Some(version), Some(branch)) = (release, &world.branch) {
        let offer = Offer::of(version, manifest);
        for channel in offer.served() {
            let path = manifest.path(channel);
            match branch.feed(channel).and_then(|held| named(&held.bytes)) {
                Some(named) if named >= *version => {}
                Some(named) => found.push(format!(
                    "{path} names {named}, which is earlier than {version}: it is not offered yet"
                )),
                None => found.push(format!("{path} names no release")),
            }
        }
    }
    if !found.is_empty() {
        return Err(Failure::new(format!(
            "the feeds do not hold:\n- {}",
            found.join("\n- ")
        )));
    }
    let key = public
        .key
        .as_deref()
        .ok_or_else(|| Failure::new("a proof needs the update key"))?;
    let mut tags: BTreeSet<String> = world.named.keys().cloned().collect();
    tags.extend(release.map(|version| format!("v{version}")));
    let (mut wrong, archives) = retained::all(api, &world.releases, &tags, key, manifest)?;
    if let (Some(version), Some(held)) = (release, held) {
        let tag = format!("v{version}");
        wrong.extend(held_problems(api, &world, &tag, held, archives.get(&tag))?);
    }
    if !wrong.is_empty() {
        return Err(Failure::new(format!(
            "the releases the feeds name do not hold:\n- {}",
            wrong.join("\n- ")
        )));
    }
    let wanted = expected(&world, manifest, &public.raw, &public.download)?;
    let mut reads = 0;
    for want in &wanted {
        for encoding in Encoding::ALL {
            if let Err(problem) = prove_one(want, encoding, public, &mut reads) {
                wrong.push(problem);
            }
        }
    }
    for archive in archives.values() {
        for encoding in Encoding::ALL {
            if let Err(problem) = prove_archive(
                archive,
                "the bytes the API holds, verified, are",
                encoding,
                public,
                &mut reads,
            ) {
                wrong.push(problem);
            }
        }
    }
    if !wrong.is_empty() {
        return Err(Failure::new(format!(
            "the public does not serve what the API holds:\n- {}",
            wrong.join("\n- ")
        )));
    }
    api.last_read()?;
    Ok(Proved { reads })
}

/// A tag's own proof of its archive, after its publication: the archive of its release, at its
/// address, downloads as the bytes this run built and verified, asked for in each way. It reads no
/// document, feed or listing: what is expected is what the run holds.
pub fn prove_built_archive(public: &Public, built: &Verified) -> Result<Proved, Failure> {
    let mut reads = 0;
    let wrong: Vec<String> = Encoding::ALL
        .into_iter()
        .filter_map(|encoding| {
            prove_archive(built, "the archive built is", encoding, public, &mut reads).err()
        })
        .collect();
    if wrong.is_empty() {
        Ok(Proved { reads })
    } else {
        Err(Failure::new(format!(
            "the archive does not download as the one built:\n- {}",
            wrong.join("\n- ")
        )))
    }
}

/// The channels a release is offered on.
pub fn served_by(version: &Version, manifest: &Manifest) -> Vec<Channel> {
    Offer::of(version, manifest).served()
}
