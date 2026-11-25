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
//!
//! **What is expected is never chosen by what is read.** An operation that writes the feeds
//! holds the proof to what it planned, built and verified ([`Pinned`]): a state that moved from
//! that fails the proof. A tag's publication expects the archive it built ([`prove_built_archive`]).
//! A document never says which file is downloaded: the archive of a release is the one its
//! version gives (`ReleaseAssets`), and a document that names another address is a problem.

use std::collections::BTreeMap;

use crate::api::Api;
use crate::assets::{name_of, ReleaseAssets};
use crate::failure::Failure;
use crate::manifest::Manifest;
use crate::read::{body, sha256, until, Encoding, Patience};
use crate::rule::Offer;
use crate::state::{expected, named, problems, read, Expect, Wait, World, LATEST};
use crate::valid::archive_url_of;
use crate::version::{named_release, Channel, Version};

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

/// What an operation planned, built or verified before its proof, which the proof holds the
/// API and the public to: the bytes each feed address serves, by the name the proof gives it (a
/// path of the branch, or an old feed's release), and the SHA-256 of each archive the operation
/// verified, by tag. Empty for a proof that follows no operation (`feeds prove`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pinned {
    pub documents: BTreeMap<String, Vec<u8>>,
    pub archives: BTreeMap<String, String>,
}

impl Pinned {
    /// Every feed address as `world` holds it, for an operation to put what it writes over.
    pub fn of(world: &World, manifest: &Manifest) -> Self {
        let mut documents = BTreeMap::new();
        for channel in Channel::ALL {
            if let Some(held) = world
                .branch
                .as_ref()
                .and_then(|branch| branch.feed(channel))
            {
                documents.insert(manifest.path(channel).to_string(), held.bytes.clone());
            }
        }
        for old in &world.old {
            if let Some(bytes) = &old.latest {
                documents.insert(old.feed.name.clone(), bytes.clone());
            }
        }
        Self {
            documents,
            archives: BTreeMap::new(),
        }
    }
}

/// The name of the archive of the release `version`: from the version, never from a document.
pub fn archive_name(version: &Version) -> String {
    name_of(&ReleaseAssets::of(version).archive).to_string()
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

/// An archive a proof reads: where (under the base the public is read from), the release and file
/// it is, and the SHA-256 expected of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveWant {
    pub url: String,
    pub tag: String,
    pub file: String,
    pub sha256: String,
}

impl ArchiveWant {
    /// The archive of `version`, read under `download`, expected to be `sha256`.
    fn of(download: &str, version: &Version, sha256: String) -> Self {
        let tag = format!("v{version}");
        let file = archive_name(version);
        Self {
            url: format!("{download}/{tag}/{file}"),
            tag,
            file,
            sha256,
        }
    }
}

/// A document a proof holds to its release: its name, its bytes, and the release it is the
/// `latest.json` of, where the proof knows that (the release asked for) and the document does not
/// say.
type Document = (String, Vec<u8>, Option<Version>);

/// The archives of the releases the documents `docs` are of, each the file the release's version
/// gives, with the identity the API holds for it; and what is wrong: a document that names
/// another address, an archive that is not there, or one that is not what this run verified.
fn archive_wants(
    api: &Api,
    releases: &crate::api::Releases,
    download: &str,
    docs: &[Document],
    pinned: &Pinned,
) -> Result<(Vec<ArchiveWant>, Vec<String>), Failure> {
    let mut wants: Vec<ArchiveWant> = Vec::new();
    let mut wrong = Vec::new();
    for (name, bytes, of) in docs {
        let Some(version) = of.clone().or_else(|| named_release(bytes)) else {
            wrong.push(format!("{name} names no release"));
            continue;
        };
        let tag = format!("v{version}");
        let file = archive_name(&version);
        let address = format!(
            "https://github.com/{}/releases/download/{tag}/{file}",
            api.repo()
        );
        match archive_url_of(bytes) {
            None => wrong.push(format!("{name} names no archive")),
            Some(url) if url != address => wrong.push(format!(
                "{name} names the archive {url}, which is not the archive of that release, {address}"
            )),
            Some(_) => {}
        }
        let Some(release) = releases.public(&tag)? else {
            wrong.push(format!("{name} is of {tag}, which is not a public release"));
            continue;
        };
        let Some(asset) = release.asset(&file) else {
            wrong.push(format!("{name}: {tag} holds no {file}"));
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
        let held = api.identity(asset)?;
        if let Some(verified) = pinned.archives.get(&tag).filter(|sha| **sha != held) {
            wrong.push(format!(
                "{file} of {tag} is {held} in the API, and this run verified {verified}: it was replaced meanwhile"
            ));
        }
        let sha256 = pinned.archives.get(&tag).cloned().unwrap_or(held);
        let want = ArchiveWant::of(download, &version, sha256);
        if !wants.contains(&want) {
            wants.push(want);
        }
    }
    Ok((wants, wrong))
}

/// Waits for one archive, asked for in one way, to download as expected; `holds` says whose the
/// expectation is.
fn prove_archive(
    want: &ArchiveWant,
    holds: &str,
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
            "{} ({}) downloads as {hash}, and {holds} {} for {} of {}",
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

/// The documents whose archives a proof reads: what each feed address serves, and the release's
/// own where one is named.
fn documents_of(
    api: &Api,
    world: &World,
    wanted: &[Expect],
    release: Option<&Version>,
) -> Result<(Vec<Document>, Vec<String>), Failure> {
    let mut docs: Vec<Document> = wanted
        .iter()
        .map(|want| (want.name.clone(), want.bytes.clone(), None))
        .collect();
    let mut wrong = Vec::new();
    if let Some(version) = release {
        let tag = format!("v{version}");
        match world
            .releases
            .public(&tag)?
            .and_then(|found| found.asset(LATEST))
        {
            Some(asset) => docs.push((
                format!("{tag}'s latest.json"),
                api.bytes(asset)?,
                Some(version.clone()),
            )),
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

/// Proves the state: the invariant, then every public address, then the archive of every release a
/// document names. With `release`, that release is offered on each feed it serves and its own
/// archive is read too; with `archives`, each release the old feeds name is held to what a client
/// needs of it.
///
/// Each address is read three ways (no `Accept-Encoding`, `identity` and `gzip`), and each archive
/// at its release's address. What the public served is held to the state it was read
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
    prove_pinned(api, manifest, public, release, archives, &Pinned::default())
}

/// [`prove`], held to what the run's operation planned, built and verified: a state that is not
/// that, before the public reads or after them, fails the proof.
pub fn prove_pinned(
    api: &Api,
    manifest: &Manifest,
    public: &Public,
    release: Option<&Version>,
    archives: bool,
    pinned: &Pinned,
) -> Result<Proved, Failure> {
    let mut reads = 0;
    for _ in 0..AGAIN {
        let (proved, held) = prove_once(api, manifest, public, release, archives, pinned)?;
        reads += proved.reads;
        let after = read(api, manifest)?;
        let (again, wrong) = held_of(api, &after, manifest, public, release, pinned)?;
        if wrong.is_empty() && again == held {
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
    pinned: &Pinned,
) -> Result<(Held, Vec<String>), Failure> {
    let feeds = expected(world, manifest, &public.raw, &public.download)?;
    let (docs, mut wrong) = documents_of(api, world, &feeds, release)?;
    for (name, planned) in &pinned.documents {
        match feeds.iter().find(|want| want.name == *name) {
            Some(want) if want.bytes == *planned => {}
            Some(want) => wrong.push(format!(
                "{name} holds {} in the API, and this run planned {}: another run wrote it, or somebody did",
                describe(&want.bytes),
                describe(planned)
            )),
            None => wrong.push(format!("{name} is not in the API, and this run planned it")),
        }
    }
    let (archives, more) = archive_wants(api, &world.releases, &public.download, &docs, pinned)?;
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
    pinned: &Pinned,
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
    let (held, mut wrong) = held_of(api, &world, manifest, public, release, pinned)?;
    if !pinned.documents.is_empty() && !wrong.is_empty() {
        // Nothing public is read against a state this run did not make.
        return Err(Failure::new(format!(
            "the API does not hold what this run planned: run it again\n- {}",
            wrong.join("\n- ")
        )));
    }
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
            if let Err(problem) = prove_archive(want, "the API lists", encoding, public, &mut reads)
            {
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

/// A tag's own proof of its archive, after its publication: the archive of `version`, at its
/// release's address, downloads as `sha256`, the bytes this run built, asked for in each way. It
/// reads no document, feed or listing: what is expected is what the run holds.
pub fn prove_built_archive(
    public: &Public,
    version: &Version,
    sha256: &str,
) -> Result<Proved, Failure> {
    let want = ArchiveWant::of(&public.download, version, sha256.to_string());
    let mut reads = 0;
    let wrong: Vec<String> = Encoding::ALL
        .into_iter()
        .filter_map(|encoding| {
            prove_archive(&want, "the archive built is", encoding, public, &mut reads).err()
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
