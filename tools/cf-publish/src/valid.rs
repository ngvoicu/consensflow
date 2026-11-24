//! What a document must be, to be a feed's: valid as the installed app requires of it
//! (`validate_release` in `app/src-tauri/src/updates/check.rs`, and the updater's own parsing),
//! and what only the publisher can check on top of that, about the release it names.
//!
//! The document, in one function ([`document_problems`]), is judged by what ConsensFlow's own
//! tooling writes, and only that: a canonical semantic version that the channel accepts; notes of
//! at most 64 KiB; a `pub_date` in RFC 3339; one `darwin-aarch64` entry with exactly a `url`, the
//! release's own download address `https://github.com/<repo>/releases/download/v<version>/<file>`
//! (no port, no user), and a base64 `signature`; a macOS minimum that reads, where one is
//! declared; and no other field. It does not model every document the updater plugin would take:
//! a document it refuses that the plugin takes only refuses a publication. The other direction is
//! held by the app's differential test (`app/src-tauri/src/updates/differential.rs`): every
//! document accepted here is parsed by the plugin's own `RemoteRelease`.
//!
//! The publisher's side ([`release_problems`], [`signature_problems`]): the address names a file
//! of that release, the signature is the text of the release's `.sig` file, and it verifies the
//! archive's bytes under the update key.

use serde_json::Value;

use crate::api::Release;
use crate::assets::TARGET;
use crate::manifest::numbers;
use crate::sums::check_archive_signature;
use crate::version::{Channel, Version};

/// The most bytes of a feed the Windows page reads (`FEED_MAX_BYTES` of `update_page.rs`).
pub const BODY_LIMIT: usize = 1024 * 1024;

/// The most bytes of release notes the app takes.
pub const NOTES_LIMIT: usize = 64 * 1024;

fn field<'a>(document: &'a Value, name: &str) -> Option<&'a Value> {
    document.get(name)
}

/// Whether `text` is a date and time as RFC 3339 writes one.
pub fn is_rfc3339(text: &str) -> bool {
    let bytes = text.as_bytes();
    let digits = |from: usize, to: usize| {
        bytes
            .get(from..to)
            .is_some_and(|part| part.iter().all(u8::is_ascii_digit))
    };
    let number = |from: usize, to: usize| -> u32 { text[from..to].parse().unwrap_or(u32::MAX) };
    if bytes.len() < 20
        || !(digits(0, 4)
            && bytes[4] == b'-'
            && digits(5, 7)
            && bytes[7] == b'-'
            && digits(8, 10)
            && matches!(bytes[10], b'T' | b't')
            && digits(11, 13)
            && bytes[13] == b':'
            && digits(14, 16)
            && bytes[16] == b':'
            && digits(17, 19))
    {
        return false;
    }
    let (year, month, day) = (number(0, 4), number(5, 7), number(8, 10));
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let longest = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    if day < 1 || day > longest || number(11, 13) > 23 || number(14, 16) > 59 || number(17, 19) > 59
    {
        return false;
    }
    let mut at = 19;
    if bytes[at] == b'.' {
        let start = at + 1;
        at = start;
        while bytes.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
        if at == start {
            return false;
        }
    }
    match &bytes[at..] {
        [b'Z' | b'z'] => true,
        [b'+' | b'-', ..] => {
            bytes.len() == at + 6
                && digits(at + 1, at + 3)
                && bytes[at + 3] == b':'
                && digits(at + 4, at + 6)
                && number(at + 1, at + 3) <= 23
                && number(at + 4, at + 6) <= 59
        }
        _ => false,
    }
}

/// Whether `text` is base64 as the signer writes it: the standard alphabet, padded.
pub fn is_base64(text: &str) -> bool {
    let body = text.trim_end_matches('=');
    text.len().is_multiple_of(4)
        && text.len() - body.len() <= 2
        && !text.is_empty()
        && body
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
}

/// The archive address a latest.json names for the Mac, as the app requires it.
fn address_problems(url: &str, repo: &str, version: &Version) -> Option<String> {
    let wrong = |why: &str| {
        Some(format!(
            "its {TARGET} address {url} is not a ConsensFlow release file of {version}: {why}"
        ))
    };
    let Some(rest) = url.strip_prefix("https://github.com/") else {
        return wrong("it is not https://github.com/…");
    };
    if rest.contains(['?', '#', '@', '\\']) || url.chars().any(|c| c.is_control() || c == ' ') {
        return wrong("it has a query, a fragment, a user or a stray character");
    }
    let prefix = format!("{repo}/releases/download/v{version}/");
    let Some(file) = rest.strip_prefix(&prefix) else {
        return wrong(&format!("it is not under {prefix}"));
    };
    if !file.ends_with(".app.tar.gz")
        || !file.contains(version.as_str())
        || !file
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return wrong("its file is not a versioned .app.tar.gz");
    }
    None
}

/// What is wrong with `latest` as a feed's document for `channel`, as the installed app reads it:
/// every problem, as a sentence. `repo` is the repository the address must name; `claimed`, where
/// given, the release the document must name.
pub fn document_problems(
    latest: &[u8],
    repo: &str,
    channel: Option<Channel>,
    claimed: Option<&Version>,
) -> Vec<String> {
    // The Windows page reads the body whole and refuses one over this many bytes.
    if latest.len() > BODY_LIMIT {
        return vec![format!(
            "it is {} bytes, over the {BODY_LIMIT} the Windows page reads",
            latest.len()
        )];
    }
    let Ok(document) = serde_json::from_slice::<Value>(latest) else {
        return vec!["it is not JSON".to_string()];
    };
    if !document.is_object() {
        return vec!["it is not a JSON object".to_string()];
    }
    let mut problems = Vec::new();
    let version = match field(&document, "version").and_then(Value::as_str) {
        Some(text) => match Version::parse(text) {
            Ok(version) if version.is_canonical() => Some(version),
            _ => {
                problems.push(format!(
                    "it names {text}, which is not a canonical semantic version"
                ));
                None
            }
        },
        None => {
            problems.push("it names no release".to_string());
            None
        }
    };
    if let Some(version) = &version {
        if claimed.is_some_and(|claimed| claimed.as_str() != version.as_str()) {
            problems.push(format!(
                "it names {version}, not the release it is for ({})",
                claimed.map(Version::as_str).unwrap_or_default()
            ));
        }
        if version.is_prerelease() && !version.first_identifier_is("alpha") {
            problems.push(format!(
                "{version} is a prerelease of no channel: only alphas are offered"
            ));
        }
        if channel == Some(Channel::Stable) && version.is_prerelease() {
            problems.push(format!(
                "the stable channel may not name the prerelease {version}"
            ));
        }
    }
    // ConsensFlow's own tooling writes one form of each field, and nothing else: `prepare-update`
    // writes `version`, `notes`, `pub_date`, one `darwin-aarch64` entry with its `url` and
    // `signature`, and `consensflow.minimum_system.macos`. A document with another field, or a
    // field in another form, is not judged by a model of what the updater plugin might take: it
    // is refused. (The app's tests hold every document accepted here to the plugin's own parser.)
    for key in document
        .as_object()
        .into_iter()
        .flatten()
        .map(|(key, _)| key)
    {
        if !["version", "notes", "pub_date", "platforms", "consensflow"].contains(&key.as_str()) {
            problems.push(format!(
                "it holds {key}, a field the release tooling does not write"
            ));
        }
    }
    match field(&document, "notes") {
        Some(Value::String(notes)) => {
            if notes.len() > NOTES_LIMIT {
                problems.push(format!(
                    "its notes are {} bytes, over the {NOTES_LIMIT} the app takes",
                    notes.len()
                ));
            }
        }
        _ => problems.push("its notes are not text".to_string()),
    }
    match field(&document, "pub_date").and_then(Value::as_str) {
        Some(date) if is_rfc3339(date) => {}
        Some(date) => problems.push(format!("its pub_date {date:?} is not an RFC 3339 time")),
        None => problems.push("it has no pub_date".to_string()),
    }
    match document.get("platforms").and_then(Value::as_object) {
        None => problems.push("its platforms are not a map".to_string()),
        Some(platforms) => {
            for key in platforms.keys().filter(|key| key.as_str() != TARGET) {
                problems.push(format!(
                    "it has a {key} entry, and the release tooling writes only {TARGET}"
                ));
            }
            match platforms.get(TARGET) {
                None => problems.push(format!("it has no {TARGET} entry")),
                Some(entry) => {
                    for key in entry
                        .as_object()
                        .into_iter()
                        .flatten()
                        .map(|(key, _)| key)
                        .filter(|key| !["url", "signature"].contains(&key.as_str()))
                    {
                        problems.push(format!("its {TARGET} entry holds {key}, a field the release tooling does not write"));
                    }
                    match entry.get("url").and_then(Value::as_str) {
                        None | Some("") => {
                            problems.push(format!("its {TARGET} entry has no archive address"));
                        }
                        Some(url) => {
                            if let Some(version) = &version {
                                problems.extend(address_problems(url, repo, version));
                            }
                        }
                    }
                    if !entry
                        .get("signature")
                        .and_then(Value::as_str)
                        .is_some_and(is_base64)
                    {
                        problems.push(format!("its {TARGET} signature is not base64 text"));
                    }
                }
            }
        }
    }
    if let Some(held) = document.get("consensflow") {
        match held.as_object() {
            None => problems.push(
                "its consensflow is not an object, which the app reads as an unreadable minimum"
                    .to_string(),
            ),
            Some(object) => {
                for key in object.keys().filter(|key| key.as_str() != "minimum_system") {
                    problems.push(format!(
                        "its consensflow holds {key}, a field the release tooling does not write"
                    ));
                }
                // Absent as a whole, as the older releases have it, or complete, as the tooling
                // writes it: an object with its `macos` leaf. Never half of one.
                match object.get("minimum_system") {
                    None => problems.push(
                        "its consensflow holds no minimum_system: it is absent, or complete"
                            .to_string(),
                    ),
                    Some(Value::Object(minimum)) => {
                        for key in minimum.keys().filter(|key| key.as_str() != "macos") {
                            problems.push(format!("its minimum_system holds {key}, a field the release tooling does not write"));
                        }
                        match minimum.get("macos") {
                            None => problems.push(
                                "its minimum_system holds no macos: it is absent, or complete"
                                    .to_string(),
                            ),
                            Some(declared) if declared.as_str().and_then(numbers).is_none() => {
                                problems.push(format!(
                                    "it declares a macos minimum that cannot be read ({declared})"
                                ));
                            }
                            Some(_) => {}
                        }
                    }
                    Some(_) => problems.push(
                        "its consensflow.minimum_system is not an object, which the app reads as an unreadable minimum"
                            .to_string(),
                    ),
                }
            }
        }
    }
    problems
}

/// The file of the release the document's Mac address names, where the address is well formed.
pub fn archive_name_of(latest: &[u8]) -> Option<String> {
    let document: Value = serde_json::from_slice(latest).ok()?;
    let url = document
        .get("platforms")?
        .get(TARGET)?
        .get("url")?
        .as_str()?;
    url.rsplit('/').next().map(str::to_string)
}

/// The address the document gives the Mac archive, exactly as it is written.
pub fn archive_url_of(latest: &[u8]) -> Option<String> {
    let document: Value = serde_json::from_slice(latest).ok()?;
    document
        .get("platforms")?
        .get(TARGET)?
        .get("url")?
        .as_str()
        .map(str::to_string)
}

/// The signature the document gives the Mac archive.
pub fn signature_of(latest: &[u8]) -> Option<String> {
    let document: Value = serde_json::from_slice(latest).ok()?;
    document
        .get("platforms")?
        .get(TARGET)?
        .get("signature")?
        .as_str()
        .map(str::to_string)
}

/// What is wrong with the document's claim on `release` that no document alone can tell: the
/// archive it names is a file of that release, and the `.sig` file there holds its signature.
/// `sig_file` is the text of the `.sig` asset where the release holds one.
pub fn release_problems(latest: &[u8], release: &Release, sig_file: Option<&[u8]>) -> Vec<String> {
    let mut problems = Vec::new();
    let Some(archive) = archive_name_of(latest) else {
        return vec!["it names no archive".to_string()];
    };
    if !release.has(&archive) {
        problems.push(format!(
            "the release {} holds no file {archive}",
            release.tag
        ));
    }
    let signature_name = format!("{archive}.sig");
    if !release.has(&signature_name) {
        problems.push(format!(
            "the release {} holds no {signature_name}",
            release.tag
        ));
    } else if let (Some(file), Some(given)) = (sig_file, signature_of(latest)) {
        if String::from_utf8_lossy(file).trim() != given.trim() {
            problems.push(format!(
                "its {TARGET} signature is not the text of {signature_name}"
            ));
        }
    }
    problems
}

/// Whether the signature `sig` (the text of the `.sig` file) verifies the archive's `bytes`,
/// named `name`, under the update key `key`.
pub fn signature_problems(key: &str, sig: &[u8], bytes: &[u8], name: &str) -> Vec<String> {
    match check_archive_signature(key, sig, bytes) {
        Ok(()) => Vec::new(),
        Err(why) => vec![format!(
            "the signature of {name} does not verify its bytes under the update key: {why}"
        )],
    }
}
