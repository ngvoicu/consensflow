//! `feeds prove`: the only final proof. It writes nothing. It builds what every public address
//! must serve from the API's state alone ([`crate::state`]), then reads the addresses as an app
//! does (no query added, once with no `Accept-Encoding` and once with `gzip`) until each serves
//! exactly those bytes: up to ten minutes for a raw address (twice its cache's lifetime) and five
//! for a release download. Anything else at the bound, a 404 on either new address included, is a
//! failure that names the address, what it served and what the API holds.
//!
//! With a release it also holds that each feed the release is offered on names it or a later
//! authentic release, and that its archive downloads to its listed hash; with `archives`, the
//! archive each old feed names too. Nothing but this module reads a public address to prove, and
//! nothing it reads decides anything.

use crate::api::Api;
use crate::assets::ReleaseAssets;
use crate::failure::Failure;
use crate::manifest::Manifest;
use crate::read::{body, sha256, until, Encoding, Patience};
use crate::rule::Offer;
use crate::state::{expected, named, problems, read, Expect, Wait, World};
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

/// The files of `version`'s release the proof holds to their listed hashes: its Mac archive.
fn archive_problems(
    api: &Api,
    world: &World,
    version: &Version,
    public: &Public,
    reads: &mut usize,
) -> Result<Vec<String>, Failure> {
    let tag = format!("v{version}");
    let Some(release) = world.releases.public(&tag)? else {
        return Ok(vec![format!("{tag} is not a public release")]);
    };
    let name = ReleaseAssets::of(version).archive;
    let archive = crate::assets::name_of(&name);
    let Some(asset) = release.asset(archive) else {
        return Ok(vec![format!("{tag} holds no {archive}")]);
    };
    let wanted = api.identity(asset)?;
    let url = format!("{}/{tag}/{archive}", public.download);
    let mut count = 0;
    let found = until(
        public.download_patience,
        || {
            count += 1;
            sha256(&url)
        },
        |found| found.as_ref().is_ok_and(|hash| *hash == wanted),
    );
    *reads += count;
    Ok(match found {
        Ok(hash) if hash == wanted => Vec::new(),
        Ok(hash) => vec![format!(
            "{url} downloads as {hash}, and the API lists {wanted}"
        )],
        Err(refusal) => vec![format!("{url} cannot be downloaded ({})", refusal.why)],
    })
}

/// Proves the state: the invariant, then every public address. With `release`, that release
/// is offered on each feed it serves, and its archive downloads as listed; with `archives`, the
/// archives the old feeds name download as listed.
///
/// What the public served is held to the state it was read against, and the state is read again
/// after the public reads: a ref or an old feed's asset that moved meanwhile (another run's fast
/// forward) means the proof described bytes that are not the ones now held. It is made again
/// against the new state, a bounded number of times, and then it fails.
pub fn prove(
    api: &Api,
    manifest: &Manifest,
    public: &Public,
    release: Option<&Version>,
    archives: bool,
) -> Result<Proved, Failure> {
    let mut reads = 0;
    for _ in 0..AGAIN {
        let (proved, wanted) = prove_once(api, manifest, public, release, archives)?;
        reads += proved.reads;
        let after = read(api, manifest)?;
        if expected(&after, manifest, &public.raw, &public.download)? == wanted {
            return Ok(Proved { reads });
        }
    }
    Err(Failure::new(format!(
        "the state moved while it was proved, {AGAIN} times: another run writes the feeds; run this again when it has ended"
    )))
}

/// How many times a proof is made again against a state that moved under it.
const AGAIN: usize = 3;

/// One proof, against one reading of the state: what it proved, and what each address was held to.
fn prove_once(
    api: &Api,
    manifest: &Manifest,
    public: &Public,
    release: Option<&Version>,
    archives: bool,
) -> Result<(Proved, Vec<Expect>), Failure> {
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
    let wanted = expected(&world, manifest, &public.raw, &public.download)?;
    let mut reads = 0;
    let mut wrong = Vec::new();
    for want in &wanted {
        for encoding in Encoding::BOTH {
            if let Err(problem) = prove_one(want, encoding, public, &mut reads) {
                wrong.push(problem);
            }
        }
    }
    let mut named_versions: Vec<Version> = Vec::new();
    if let Some(version) = release {
        named_versions.push(version.clone());
    }
    if archives {
        for old in &world.old {
            if let Some(version) = old.latest.as_deref().and_then(named) {
                named_versions.push(version);
            }
        }
    }
    named_versions.sort();
    named_versions.dedup();
    for version in &named_versions {
        wrong.extend(archive_problems(api, &world, version, public, &mut reads)?);
    }
    if archives {
        // What the old feeds name is what the old apps still install: each retained release is
        // held to what a client needs of it, not only to the bytes its feed serves.
        let key = public.key.as_deref().ok_or_else(|| {
            Failure::new("proving the retained releases needs the update key".to_string())
        })?;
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
    Ok((Proved { reads }, wanted))
}

/// The channels a release is offered on.
pub fn served_by(version: &Version, manifest: &Manifest) -> Vec<Channel> {
    Offer::of(version, manifest).served()
}
