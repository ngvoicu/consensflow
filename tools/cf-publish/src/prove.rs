//! `feeds prove`: the only final proof. It writes nothing. It builds what every public address
//! must serve from the API's state alone ([`crate::state`]), then reads the addresses as an app
//! does (no query added, asking each of the three ways: no `Accept-Encoding`, `identity` and `gzip`) until each serves
//! exactly those bytes: up to ten minutes for a raw address (twice its cache's lifetime) and five
//! for a release download. Anything else at the bound, a 404 on either new address included, is a
//! failure that names the address, what it served and what the API holds.
//!
//! With a release it also holds that each feed the release is offered on names it or a later
//! authentic release, and that its archive downloads to its listed hash; with `archives`, the
//! archive each old feed names too. Nothing but this module reads a public address to prove, and
//! nothing it reads decides anything.

use crate::api::Api;
use crate::failure::Failure;
use crate::manifest::Manifest;
use crate::read::{body, sha256, until, Encoding, Patience};
use crate::rule::Offer;
use crate::state::{expected, named, problems, read, Expect, Wait, World, LATEST};
use crate::valid::archive_url_of;
use crate::version::{Channel, Version};

/// Where the public is read, and how long each kind of address is waited on.
#[derive(Clone, Debug)]
pub struct Public {
    /// Where the branch is served: `…/refs/heads/<branch>`.
    pub raw: String,
    /// Where a release's files are downloaded from: `<base>/<tag>/<name>`.
    pub download: String,
    pub raw_patience: Patience,
    pub download_patience: Patience,
    /// The update key the retained releases' archives are verified under (`archives`).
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

/// An archive a document names: where it is read (the address the document gives, under the base
/// the public is read from), the release and file that address is, and the identity the API holds
/// for that file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveWant {
    pub url: String,
    pub tag: String,
    pub file: String,
    pub sha256: String,
}

/// The release and file the address `url` of a document is, where it is a download of `repo`.
fn split_address(url: &str, repo: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix(&format!("https://github.com/{repo}/releases/download/"))?;
    let (tag, file) = rest.split_once('/')?;
    (!tag.is_empty() && !file.is_empty() && !file.contains('/'))
        .then(|| (tag.to_string(), file.to_string()))
}

/// The archives the documents `docs` (a name and the bytes of each) name: each at the address the
/// document gives, never at a canonical file name, with the API's identity of the file that
/// address is; and what cannot be read as one.
fn archive_wants(
    api: &Api,
    releases: &crate::api::Releases,
    download: &str,
    docs: &[(String, Vec<u8>)],
) -> Result<(Vec<ArchiveWant>, Vec<String>), Failure> {
    let mut wants: Vec<ArchiveWant> = Vec::new();
    let mut wrong = Vec::new();
    for (name, bytes) in docs {
        let Some(url) = archive_url_of(bytes) else {
            wrong.push(format!("{name} names no archive"));
            continue;
        };
        let Some((tag, file)) = split_address(&url, api.repo()) else {
            wrong.push(format!(
                "{name} names the archive {url}, which is no download of a release of {}",
                api.repo()
            ));
            continue;
        };
        let Some(release) = releases.public(&tag)? else {
            wrong.push(format!(
                "{name} names the archive {url}, and {tag} is not a public release"
            ));
            continue;
        };
        let Some(asset) = release.asset(&file) else {
            wrong.push(format!(
                "{name} names the archive {url}, and {tag} holds no {file}"
            ));
            continue;
        };
        if asset
            .state
            .as_deref()
            .is_some_and(|state| state != "uploaded")
        {
            wrong.push(format!("{file} of {tag} is not fully uploaded"));
            continue;
        }
        let want = ArchiveWant {
            url: format!("{download}/{tag}/{file}"),
            tag,
            file,
            sha256: api.identity(asset)?,
        };
        if !wants.contains(&want) {
            wants.push(want);
        }
    }
    Ok((wants, wrong))
}

/// Waits for one archive, asked for in one way, to download as the API lists it.
fn prove_archive(
    want: &ArchiveWant,
    encoding: Encoding,
    public: &Public,
    reads: &mut usize,
) -> Result<(), String> {
    let mut count = 0;
    let found = until(
        public.download_patience,
        || {
            count += 1;
            sha256(&want.url, encoding)
        },
        |found| found.as_ref().is_ok_and(|hash| *hash == want.sha256),
    );
    *reads += count;
    match found {
        Ok(hash) if hash == want.sha256 => Ok(()),
        Ok(hash) => Err(format!(
            "{} ({}) downloads as {hash}, and the API lists {} for {} of {}",
            want.url,
            encoding.name(),
            want.sha256,
            want.file,
            want.tag
        )),
        Err(refusal) => Err(format!(
            "{} ({}) cannot be downloaded ({})",
            want.url,
            encoding.name(),
            refusal.why
        )),
    }
}

/// A document's name and its bytes.
type Documents = Vec<(String, Vec<u8>)>;

/// The documents whose archives a proof reads: what each feed address serves, and the release's
/// own where one is named.
fn documents_of(
    api: &Api,
    world: &World,
    wanted: &[Expect],
    release: Option<&Version>,
) -> Result<(Documents, Vec<String>), Failure> {
    let mut docs: Vec<(String, Vec<u8>)> = wanted
        .iter()
        .map(|want| (want.name.clone(), want.bytes.clone()))
        .collect();
    let mut wrong = Vec::new();
    if let Some(version) = release {
        let tag = format!("v{version}");
        match world
            .releases
            .public(&tag)?
            .and_then(|found| found.asset(LATEST))
        {
            Some(asset) => docs.push((format!("{tag}'s latest.json"), api.bytes(asset)?)),
            None => wrong.push(format!("{tag} is not a public release with a {LATEST}")),
        }
    }
    Ok((docs, wrong))
}

/// What a proof held the public to: the bytes each feed address serves, and the identity of each
/// archive a document names.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Held {
    feeds: Vec<Expect>,
    archives: Vec<ArchiveWant>,
}

/// Proves the state: the invariant, then every public address, then every archive a document
/// names. With `release`, that release is offered on each feed it serves and its own archive is
/// read too; with `archives`, each release the old feeds name is held to what a client needs of it.
///
/// Each address is read three ways (no `Accept-Encoding`, `identity` and `gzip`), and each archive
/// at the address its document gives. What the public served is held to the state it was read
/// against, and the state is read again after the public reads, the identities of the archives
/// among it: a ref, an old feed's asset or an archive that moved meanwhile means the proof described
/// bytes that are not the ones now held. It is made again against the new state, a bounded number
/// of times, and then it fails.
pub fn prove(
    api: &Api,
    manifest: &Manifest,
    public: &Public,
    release: Option<&Version>,
    archives: bool,
) -> Result<Proved, Failure> {
    let mut reads = 0;
    for _ in 0..AGAIN {
        let (proved, held) = prove_once(api, manifest, public, release, archives)?;
        reads += proved.reads;
        let after = read(api, manifest)?;
        if held_of(api, &after, manifest, public, release)?.0 == held {
            return Ok(Proved { reads });
        }
    }
    Err(Failure::new(format!(
        "the state moved while it was proved, {AGAIN} times: another run writes the feeds; run this again when it has ended"
    )))
}

/// How many times a proof is made again against a state that moved under it.
const AGAIN: usize = 3;

/// What the API holds now of every address a proof reads, and what stops the proof from holding it.
fn held_of(
    api: &Api,
    world: &World,
    manifest: &Manifest,
    public: &Public,
    release: Option<&Version>,
) -> Result<(Held, Vec<String>), Failure> {
    let feeds = expected(world, manifest, &public.raw, &public.download)?;
    let (docs, mut wrong) = documents_of(api, world, &feeds, release)?;
    let (archives, more) = archive_wants(api, &world.releases, &public.download, &docs)?;
    wrong.extend(more);
    Ok((Held { feeds, archives }, wrong))
}

/// One proof, against one reading of the state: what it proved, and what it held the public to.
fn prove_once(
    api: &Api,
    manifest: &Manifest,
    public: &Public,
    release: Option<&Version>,
    archives: bool,
) -> Result<(Proved, Held), Failure> {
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
    let (held, mut wrong) = held_of(api, &world, manifest, public, release)?;
    let mut reads = 0;
    for want in &held.feeds {
        for encoding in Encoding::ALL {
            if let Err(problem) = prove_one(want, encoding, public, &mut reads) {
                wrong.push(problem);
            }
        }
    }
    for want in &held.archives {
        for encoding in Encoding::ALL {
            if let Err(problem) = prove_archive(want, encoding, public, &mut reads) {
                wrong.push(problem);
            }
        }
    }
    if archives {
        // What the old feeds name is what the old apps still install: each retained release is
        // held to what a client needs of it, not only to the bytes its feed serves.
        let key = public.key.as_deref().ok_or_else(|| {
            Failure::new("proving the retained releases needs the update key".to_string())
        })?;
        let mut named_versions: Vec<Version> = world
            .old
            .iter()
            .filter_map(|old| old.latest.as_deref().and_then(named))
            .collect();
        named_versions.sort();
        named_versions.dedup();
        for version in &named_versions {
            wrong.extend(crate::retained::problems(
                api,
                &world.releases,
                &format!("v{version}"),
                key,
            )?);
        }
    }
    if !wrong.is_empty() {
        return Err(Failure::new(format!(
            "the public does not serve what the API holds:\n- {}",
            wrong.join("\n- ")
        )));
    }
    Ok((Proved { reads }, held))
}

/// A tag's own proof, after its publication: the archive its `latest.json` names downloads, at the
/// address the document gives and asked for in each way, as the API lists it. It reads no feed and
/// writes nothing, and reads the API's identities again afterwards: an archive that changed
/// meanwhile is proved again, or the proof fails.
pub fn prove_release_archive(
    api: &Api,
    public: &Public,
    version: &Version,
) -> Result<Proved, Failure> {
    let tag = format!("v{version}");
    let held_now = |api: &Api| -> Result<(Vec<ArchiveWant>, Vec<String>), Failure> {
        let releases = api.releases()?;
        let Some(asset) = releases
            .public(&tag)?
            .and_then(|release| release.asset(LATEST))
        else {
            return Ok((
                Vec::new(),
                vec![format!("{tag} is not a public release with a {LATEST}")],
            ));
        };
        let docs = [(format!("{tag}'s latest.json"), api.bytes(asset)?)];
        archive_wants(api, &releases, &public.download, &docs)
    };
    let mut reads = 0;
    for _ in 0..AGAIN {
        let (wants, mut wrong) = held_now(api)?;
        for want in &wants {
            for encoding in Encoding::ALL {
                if let Err(problem) = prove_archive(want, encoding, public, &mut reads) {
                    wrong.push(problem);
                }
            }
        }
        if !wrong.is_empty() {
            return Err(Failure::new(format!(
                "the archive does not download as the API lists it:\n- {}",
                wrong.join("\n- ")
            )));
        }
        if held_now(api)?.0 == wants {
            return Ok(Proved { reads });
        }
    }
    Err(Failure::new(format!(
        "the archive of {tag} changed in the API while it was proved, {AGAIN} times"
    )))
}

/// The channels a release is offered on.
pub fn served_by(version: &Version, manifest: &Manifest) -> Vec<Channel> {
    Offer::of(version, manifest).served()
}
