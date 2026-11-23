//! What a release must find true before it moves a feed, and after.
//!
//! Before: for the bridge there is nothing the feeds can say yet; for a later
//! release, the old feeds of the channels in use serve the bridge, with its
//! files ([`check_prerequisites`]). After: every file of the release downloads
//! from where it was published as the one built, its latest.json names its
//! archive, each new feed of its channels serves that latest.json, and the old
//! feeds serve the bridge ([`check_feeds`]).
//!
//! No run moves a feed backward, so a new feed may serve a later release than
//! the one checked: that is what a run of this release leaves when it is run
//! again after the later one went out. It is the only other thing a new feed
//! may serve. And since a feed that went back to the release checked would
//! serve it, the publisher leaves the check a record of what each new feed
//! named before it changed any ([`FEEDS_BEFORE`]), which a feed that now names
//! an earlier release than that is a problem against.
//!
//! Each check answers with the problems it found, as the sentences a person
//! reads: a feed or file that cannot be read is not absent, it is a problem,
//! whichever way it cannot be read.

use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use serde_json::Value;

use crate::assets::{name_of, on_disk, ReleaseAssets, TARGET};
use crate::digest::sha256_hex;
use crate::failure::Failure;
use crate::manifest::Manifest;
use crate::read::{Patience, Reader};
use crate::rule::{rules_for, Rules};
use crate::sums::{listed_in, SIGNATURE, SUMS};
use crate::version::{later_release, named_release, Channel, Version};

/// The file the publisher leaves in the release's folder, beside its
/// SHA256SUMS, for the check that follows: the release each new feed named, or
/// none, when the publisher read it before changing any. The check cannot tell,
/// from the feed alone, that it went back to the release it is asked about;
/// this is what lets it.
pub const FEEDS_BEFORE: &str = "feeds-before.json";

/// How a JSON value reads in a sentence: text as it is, and what is not there as
/// `undefined`.
fn shown(value: Option<&Value>) -> String {
    match value {
        None => "undefined".to_string(),
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
    }
}

/// The archive a latest.json names for the Mac.
fn archive_named(document: &Value) -> Option<&Value> {
    document.get("platforms")?.get(TARGET)?.get("url")
}

/// What the pinned feeds must serve, and have, for `what` (the bridge or the guard, `version`) to have
/// reached the apps that read them: each serves the bridge's own latest.json
/// (the one its release published) byte for byte, that names the bridge and its
/// archive, and the bridge's Mac archive, installer and portable download as
/// its SHA256SUMS says.
fn pinned_problems(
    what: &str,
    version: &Version,
    feeds: &[&str],
    base: &str,
    reads: &mut Reader,
) -> Vec<String> {
    let tag = format!("v{version}");
    let assets = ReleaseAssets::of(version);
    let published = match reads.file(&format!("{base}/{tag}/latest.json")) {
        Ok(body) => body,
        Err(refusal) => {
            return vec![format!(
                "{what}'s {tag}/latest.json cannot be read ({}), so no feed can be held to it",
                refusal.why
            )]
        }
    };
    let Ok(document) = serde_json::from_slice::<Value>(&published) else {
        return vec![format!("{what}'s {tag}/latest.json is not a latest.json")];
    };
    let mut problems = Vec::new();
    let archive = format!("{base}/{tag}/{}", name_of(&assets.archive));
    if document.get("version").and_then(Value::as_str) != Some(version.as_str()) {
        problems.push(format!(
            "{what}'s {tag}/latest.json names {}, not {version}",
            shown(document.get("version"))
        ));
    }
    if archive_named(&document).and_then(Value::as_str) != Some(archive.as_str()) {
        problems.push(format!(
            "{what}'s {tag}/latest.json names {} for the Mac, not {archive}",
            archive_named(&document)
                .map_or_else(|| "no archive".to_string(), |url| shown(Some(url)))
        ));
    }
    for feed in feeds {
        let found = match reads.feed(&format!("{base}/{feed}/latest.json"), &published) {
            Ok(body) => body,
            Err(refusal) => {
                problems.push(format!(
                    "{feed} cannot be read ({}): the apps before {what} read it",
                    refusal.why
                ));
                continue;
            }
        };
        if found == published {
            continue;
        }
        let named = match serde_json::from_slice::<Value>(&found) {
            Ok(Value::Null) | Err(_) => {
                problems.push(format!("{feed} serves something that is not a latest.json"));
                continue;
            }
            Ok(document) => document,
        };
        let named = named.get("version");
        problems.push(if named.and_then(Value::as_str) == Some(version.as_str()) {
            format!(
                "{feed} names {what} {version}, but is not {what}'s own latest.json byte for byte"
            )
        } else {
            format!(
                "{feed} serves {}, not {what} {version}: the apps that read it do not reach {what}",
                shown(named)
            )
        });
    }
    let sums = match reads.file(&format!("{base}/{tag}/SHA256SUMS")) {
        Ok(body) => body,
        Err(refusal) => {
            problems.push(format!(
                "{what}'s {tag}/SHA256SUMS cannot be read ({})",
                refusal.why
            ));
            return problems;
        }
    };
    let listed = match listed_in(&sums) {
        Ok(listed) => listed,
        Err(rows) => {
            problems.extend(
                rows.into_iter()
                    .map(|row| format!("{what}'s {tag}/SHA256SUMS {row}")),
            );
            return problems;
        }
    };
    for path in assets.retained() {
        let name = name_of(path);
        let Some(wanted) = listed.get(name) else {
            problems.push(format!("{what}'s {tag}/SHA256SUMS lists no {name}"));
            continue;
        };
        match reads.hash(&format!("{base}/{tag}/{name}")) {
            Err(refusal) => problems.push(format!(
                "{what}'s {name} cannot be downloaded ({})",
                refusal.why
            )),
            Ok(got) if got != *wanted => problems.push(format!(
                "{what}'s {name} does not download as the one its SHA256SUMS lists"
            )),
            Ok(_) => {}
        }
    }
    problems
}

/// What the release's own latest.json (`latest`, bytes) must say: its version,
/// and its archive at the download address it was published to.
pub fn metadata_problems(latest: &[u8], version: &Version, base: &str) -> Vec<String> {
    let wanted = format!(
        "{base}/v{version}/{}",
        name_of(&ReleaseAssets::of(version).archive)
    );
    let Ok(document) = serde_json::from_slice::<Value>(latest) else {
        return vec!["this release's latest.json is not JSON".to_string()];
    };
    let mut problems = Vec::new();
    if document.get("version").and_then(Value::as_str) != Some(version.as_str()) {
        problems.push(format!(
            "this release's latest.json names {}, not {version}",
            shown(document.get("version"))
        ));
    }
    if archive_named(&document).and_then(Value::as_str) != Some(wanted.as_str()) {
        problems.push(format!(
            "this release's latest.json names {} for the Mac, not {wanted}",
            archive_named(&document)
                .map_or_else(|| "no archive".to_string(), |url| shown(Some(url)))
        ));
    }
    problems
}

/// What the apps that read a latest.json require of it, which a feed is not moved to a document
/// without: the release it names, and for the Mac an archive address and the signature of that
/// archive (the updater refuses an entry without either). `signature_file` is the `.sig` the
/// release was built with, which the entry's signature must be.
pub fn usable_problems(
    latest: &[u8],
    version: Option<&Version>,
    signature_file: Option<&[u8]>,
) -> Vec<String> {
    let Ok(document) = serde_json::from_slice::<Value>(latest) else {
        return vec!["it is not JSON".to_string()];
    };
    let mut problems = Vec::new();
    match document.get("version").and_then(Value::as_str) {
        Some(named) if Version::parse(named).is_ok() => {
            if version.is_some_and(|version| version.as_str() != named) {
                problems.push(format!("it names {named}, not the release it is for"));
            }
        }
        _ => problems.push("it names no release".to_string()),
    }
    let entry = document
        .get("platforms")
        .and_then(|platforms| platforms.get(TARGET));
    if !entry
        .and_then(|entry| entry.get("url"))
        .and_then(Value::as_str)
        .is_some_and(|url| !url.is_empty())
    {
        problems.push(format!("its {TARGET} entry has no archive address"));
    }
    match entry
        .and_then(|entry| entry.get("signature"))
        .and_then(Value::as_str)
    {
        Some(signature) if !signature.trim().is_empty() => {
            if let Some(file) = signature_file {
                if String::from_utf8_lossy(file).trim() != signature.trim() {
                    problems.push(format!(
                        "its {TARGET} signature is not the one of the archive built"
                    ));
                }
            }
        }
        _ => problems.push(format!("its {TARGET} entry has no signature")),
    }
    problems
}

/// What the candidate's latest.json (`latest`) lacks for its release in `dir`, for a feed to be
/// moved to it: [`metadata_problems`], and what the apps require of it ([`usable_problems`]).
pub fn candidate_problems(dir: &Path, latest: &[u8], version: &Version, base: &str) -> Vec<String> {
    let mut problems = metadata_problems(latest, version, base);
    let signature = fs::read(on_disk(dir, &ReleaseAssets::of(version).signature)).ok();
    problems.extend(
        usable_problems(latest, Some(version), signature.as_deref())
            .into_iter()
            .map(|problem| format!("this release's latest.json is unusable: {problem}")),
    );
    problems
}

/// The files of the release built in `dir` that the published release `state` already holds,
/// each held to the file built by the identity the listing gives it: its size, and its digest
/// where one is listed. Read before anything is added to a partly public release.
pub fn listing_problems(
    dir: &Path,
    version: &Version,
    state: &crate::gh::ReleaseState,
) -> Result<Vec<String>, Failure> {
    let tag = format!("v{version}");
    let assets = ReleaseAssets::of(version);
    let mut problems = Vec::new();
    for path in assets.all().into_iter().chain([SUMS, SIGNATURE]) {
        let name = name_of(path);
        let Some(held) = state.asset(name) else {
            continue;
        };
        let wanted = built(dir, path)?;
        if held.size.is_some_and(|size| size != wanted.len() as u64) {
            problems.push(format!(
                "{name} is not the one built in {tag}: its size differs"
            ));
        } else if held
            .digest
            .as_deref()
            .is_some_and(|digest| digest != format!("sha256:{}", sha256_hex(&wanted)))
        {
            problems.push(format!(
                "{name} is not the one built in {tag}: its digest differs"
            ));
        }
    }
    Ok(problems)
}

/// The legacy feeds of the channels the first bridge does not move are unused: none serves this
/// release (and one that cannot be read is not known not to).
pub fn legacy_problems(
    version: &Version,
    base: &str,
    manifest: &Manifest,
    reads: &Reader,
) -> Vec<String> {
    let mut problems = Vec::new();
    for channel in Channel::ALL
        .into_iter()
        .filter(|channel| !manifest.bridge.legacy.contains(channel))
    {
        let feed = manifest.legacy.of(channel);
        let body = match reads.once(&format!("{base}/{feed}/latest.json")) {
            Ok(body) => body,
            Err(refusal) if refusal.status == Some(404) => continue,
            Err(refusal) => {
                problems.push(format!("{feed} cannot be read ({})", refusal.why));
                continue;
            }
        };
        match serde_json::from_slice::<Value>(&body) {
            Ok(Value::Null) | Err(_) => {
                problems.push(format!("{feed} serves something that is not a latest.json"));
            }
            Ok(document) => {
                if document.get("version").and_then(Value::as_str) == Some(version.as_str()) {
                    problems.push(format!(
                        "{feed} serves this release, which the rule does not move it to"
                    ));
                }
            }
        }
    }
    problems
}

/// The new feeds a release leaves as they are (the other channel's, where it moves one only): each
/// must exist and be readable, for an app that selects that channel reads it from the first bridge on.
pub fn endpoint_problems(
    rules: &Rules,
    manifest: &Manifest,
    base: &str,
    reads: &Reader,
) -> Vec<String> {
    let Some(guard) = &manifest.guard else {
        return Vec::new();
    };
    let moved = rules.feeds();
    let mut problems = Vec::new();
    for channel in Channel::ALL {
        let feed = guard.feeds.of(channel);
        if moved.iter().any(|moved| moved == feed) {
            continue;
        }
        match reads.served(&format!("{base}/{feed}/latest.json")) {
            Ok(body) if usable_problems(&body, None, None).is_empty() => {}
            Ok(_) => problems.push(format!(
                "{feed} serves something the apps cannot use: it is the feed of the {} channel from the first bridge on",
                channel.name()
            )),
            Err(refusal) => problems.push(format!(
                "{feed} cannot be read ({}): it is the feed of the {} channel from the first bridge on, and made once by `cf-publish feeds setup`",
                refusal.why,
                channel.name()
            )),
        }
    }
    problems
}

/// The bytes of `path` in the folder `dir` that was built.
fn built(dir: &Path, path: &str) -> Result<Vec<u8>, Failure> {
    fs::read(on_disk(dir, path)).map_err(|cause| {
        Failure::new(format!(
            "could not read {path} in {}: {cause}",
            dir.display()
        ))
    })
}

/// Whether every file of the release built in `dir` downloads from where it was
/// published as the one built, which is a hash read off the download beside a
/// hash of the file: the archive the apps install, the Windows files, the
/// metadata, the sums and their signature.
pub fn asset_problems(
    dir: &Path,
    version: &Version,
    base: &str,
    reads: &mut Reader,
) -> Result<Vec<String>, Failure> {
    let tag = format!("v{version}");
    let assets = ReleaseAssets::of(version);
    let mut problems = Vec::new();
    for path in assets.all().into_iter().chain([SUMS, SIGNATURE]) {
        let name = name_of(path);
        match reads.hash(&format!("{base}/{tag}/{name}")) {
            Err(refusal) => problems.push(format!(
                "{name} cannot be downloaded from {tag} ({})",
                refusal.why
            )),
            Ok(got) if got != sha256_hex(&built(dir, path)?) => {
                problems.push(format!(
                    "{name} does not download from {tag} as the one built"
                ));
            }
            Ok(_) => {}
        }
    }
    Ok(problems)
}

/// The problems with the feeds that pin the bridges `rules` needs: each serves its bridge's own
/// latest.json byte for byte, with its files (see [`pinned_problems`]).
fn pin_problems(rules: &Rules, base: &str, reads: &mut Reader) -> Vec<String> {
    rules
        .pins
        .iter()
        .flat_map(|pin| pinned_problems(pin.what, &pin.version, &[pin.feed.as_str()], base, reads))
        .collect()
}

/// What a release must find true before it moves any feed: each bridge it needs has reached the
/// feed that pins it, with its files. The problems found refuse the release, and a release the
/// rule refuses has that as its problem.
pub fn check_prerequisites(
    version: &Version,
    base: &str,
    manifest: &Manifest,
    patience: Patience,
) -> Vec<String> {
    check_prerequisites_with(version, base, manifest, &mut Reader::new(patience))
}

/// [`check_prerequisites`], read as `reads` reads: a reader made through the API decides.
pub fn check_prerequisites_with(
    version: &Version,
    base: &str,
    manifest: &Manifest,
    reads: &mut Reader,
) -> Vec<String> {
    match rules_for(version, manifest) {
        Err(refusal) => vec![refusal.to_string()],
        Ok(rules) => {
            let mut problems = pin_problems(&rules, base, reads);
            problems.extend(endpoint_problems(&rules, manifest, base, reads));
            problems
        }
    }
}

/// The feeds a release moves that are not frozen: the ones it holds to serving it, and that no
/// run moves backward.
pub fn moving_feeds(version: &Version, manifest: &Manifest) -> Vec<String> {
    rules_for(version, manifest)
        .map(|rules| {
            rules
                .open()
                .iter()
                .map(|moved| moved.feed.clone())
                .collect()
        })
        .unwrap_or_default()
}

/// What `dir`'s [`FEEDS_BEFORE`] says each feed named, by feed: the release it
/// named, or none (null: it named none). There is no record to hold the feeds
/// to where there is no such file (a check run by hand), and none where one is
/// there and does not read, which is a problem: a record is not absent because
/// it cannot be read. So is each feed's entry that is neither a release nor
/// null, while the feeds whose entries read are still held to them.
fn named_before(dir: &Path) -> (Option<HashMap<String, Option<Version>>>, Vec<String>) {
    let path = dir.join(FEEDS_BEFORE);
    let shown = path.display();
    let text = match fs::read(&path) {
        Ok(text) => text,
        Err(cause) if cause.kind() == ErrorKind::NotFound => return (None, Vec::new()),
        Err(cause) => {
            return (
                None,
                vec![format!(
                    "{shown} cannot be read ({cause}): no feed can be held to what it named before"
                )],
            )
        }
    };
    let record = match serde_json::from_slice::<Value>(&text) {
        Ok(Value::Object(record)) => record,
        Ok(_) => return (None, vec![not_a_record(&path, "not an object of feeds")]),
        Err(cause) => return (None, vec![not_a_record(&path, &cause.to_string())]),
    };
    let mut named = HashMap::new();
    let mut problems = Vec::new();
    for (feed, entry) in record {
        let version = entry.as_str().and_then(|text| Version::parse(text).ok());
        if version.is_none() && !entry.is_null() {
            problems.push(format!(
                "{shown} says {feed} named {entry}, which is no release and not null: the feed cannot be held to it"
            ));
        }
        named.insert(feed, version);
    }
    (Some(named), problems)
}

/// The problem with a [`FEEDS_BEFORE`] at `path` that is not a record (`why`).
fn not_a_record(path: &Path, why: &str) -> String {
    format!(
        "{} is not a record of what the feeds named ({why}): no feed can be held to it",
        path.display()
    )
}

/// What the feeds serve once the release built in `dir` is published, as the
/// rule says: every file of the release downloads as the one built and its
/// latest.json names its archive, each new feed of its channels serves that
/// latest.json, and the old channels in use serve the bridge with its files,
/// this release being that bridge or a later one. A new feed may name a later
/// release instead: that is what a run of this release leaves when it is run
/// again after the later one went out, since a feed is never moved backward. It
/// is the only other thing a new feed may serve: one that names an earlier
/// release, or this one with other bytes, or cannot be read, is a problem. So is
/// one that names an earlier release than it did when the publisher read it
/// ([`FEEDS_BEFORE`], where the folder holds one): a feed that serves this
/// release having gone back to it is told by that alone, so a record there
/// that does not read, or has no entry for a feed this release moves, is a
/// problem too. An old feed of a
/// channel not in use may be absent, and when it is there does not serve this
/// release, which the rule does not move it to.
pub fn check_feeds(
    dir: &Path,
    version: &Version,
    base: &str,
    manifest: &Manifest,
    patience: Patience,
) -> Result<Vec<String>, Failure> {
    check_feeds_with(
        dir,
        version,
        base,
        manifest,
        &mut Reader::new(patience),
        None,
    )
}

/// [`check_feeds`] with what decides read as `decide` reads (a reader made through the API reads
/// each asset as GitHub holds it) and the public downloads read as `confirm` reads: they are held
/// to what was decided, last, and decide nothing. Every feed the release moves is looked at,
/// the frozen ones with their frozen-at rule: one frozen at this release serves its bytes with
/// their files, one frozen later serves this release or a release after it that is not past the
/// bridge. Both new feeds must be there, and the feeds of channels not in use unused.
pub fn check_feeds_with(
    dir: &Path,
    version: &Version,
    base: &str,
    manifest: &Manifest,
    decide: &mut Reader,
    mut confirm: Option<&mut Reader>,
) -> Result<Vec<String>, Failure> {
    let rules = match rules_for(version, manifest) {
        Ok(rules) => rules,
        Err(refusal) => return Ok(vec![refusal.to_string()]),
    };
    let latest = built(dir, &ReleaseAssets::of(version).metadata)?;
    let mut problems = candidate_problems(dir, &latest, version, base);
    let (before, unread) = named_before(dir);
    problems.extend(unread);
    for moved in &rules.moves {
        let feed = moved.feed.as_str();
        let open = moved.frozen_at.is_none();
        // The publisher writes an entry for every open feed it moves, a release: a record
        // without one holds that feed to nothing.
        let was = match before
            .as_ref()
            .map(|record| record.get(feed))
            .filter(|_| open)
        {
            Some(Some(was)) => was.as_ref(),
            Some(None) => {
                problems.push(format!(
                    "{} has no entry for {feed}, which this release moves: the feed cannot be held to what it named before",
                    dir.join(FEEDS_BEFORE).display()
                ));
                None
            }
            None => None,
        };
        let url = format!("{base}/{feed}/latest.json");
        let found = decide.feed(&url, &latest);
        let body = if moved.frozen_at.as_ref() == Some(version) {
            // A frozen feed serves the bridge it is frozen at, byte for byte, with its files.
            let what = if feed == manifest.feeds.of(Channel::Alpha) && manifest.guard.is_some() {
                "Alpha's bridge"
            } else if feed == manifest.feeds.of(Channel::Stable) && manifest.guard.is_some() {
                "Stable's bridge"
            } else {
                "the bridge"
            };
            problems.extend(pinned_problems(what, version, &[feed], base, decide));
            match found {
                Ok(body) if body == latest => body,
                _ => continue,
            }
        } else {
            match found {
                Ok(body) if body == latest => body,
                Ok(body)
                    if later_release(&body, version).is_some()
                        && moved.frozen_at.as_ref().is_none_or(|frozen| {
                            named_release(&body).is_some_and(|named| named <= *frozen)
                        }) =>
                {
                    body
                }
                Ok(_) => {
                    problems.push(format!("{feed} does not serve this release's latest.json"));
                    continue;
                }
                Err(refusal) => {
                    problems.push(format!(
                        "{feed} does not serve this release's latest.json ({})",
                        refusal.why
                    ));
                    continue;
                }
            }
        };
        if let (Some(now), Some(was)) = (named_release(&body), was) {
            if now < *was {
                problems.push(format!(
                    "{feed} went backward: it named {was} when this release was published, and names {now} now"
                ));
            }
        }
        // The public download, last: held to what was decided, waiting for the CDN. Where what
        // decides is the public download, it is not asked again.
        if let Some(public) = confirm.as_deref_mut() {
            match public.feed(&url, &body) {
                Ok(served) if served == body => {}
                Ok(served)
                    if named_release(&served)
                        .zip(named_release(&body))
                        .is_some_and(|(served, decided)| served > decided) => {}
                Ok(_) => problems.push(format!(
                    "{feed} is not downloaded as GitHub holds it: the download serves other bytes"
                )),
                Err(refusal) => problems.push(format!(
                    "{feed} cannot be downloaded ({}) to confirm what GitHub holds",
                    refusal.why
                )),
            }
        }
    }
    problems.extend(pin_problems(&rules, base, decide));
    problems.extend(endpoint_problems(&rules, manifest, base, decide));
    problems.extend(legacy_problems(version, base, manifest, decide));
    problems.extend(match confirm {
        Some(public) => asset_problems(dir, version, base, public)?,
        None => asset_problems(dir, version, base, decide)?,
    });
    Ok(problems)
}
