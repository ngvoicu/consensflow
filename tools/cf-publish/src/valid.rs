//! What a document must be, to be a feed's: valid as the installed app requires of it
//! (`validate_release` in `app/src-tauri/src/updates/check.rs`, and the updater's own parsing),
//! and what only the publisher can check on top of that, about the release it names.
//!
//! The app's side, in one function ([`document_problems`]): a canonical semantic version that the
//! channel accepts; a `pub_date` in RFC 3339; notes of at most 64 KiB; for `darwin-aarch64` an
//! `https://github.com/<repo>/releases/download/v<version>/…app.tar.gz` address with no port,
//! user, query or fragment, whose file name holds the version; a signature that is not empty; and
//! a macOS minimum that reads, where one is declared. The two are held to the same verdicts by
//! one file of cases (`tests/fixtures/feed-validity/cases.json`) that this crate's test and the
//! app's test both read.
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

/// Whether `url` has a scheme, as an absolute URL does: a relative one is refused by the Mac
/// updater, which reads the whole platform map of the document.
fn is_absolute(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once(':') else {
        return false;
    };
    let mut letters = scheme.chars();
    letters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic())
        && letters.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        && (!matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https")
            || rest
                .strip_prefix("//")
                .is_some_and(|host| !host.starts_with('/')))
}

/// What is wrong with the platform map as the Mac updater reads it: every entry, whatever
/// platform it is for, is an object with an absolute `url` and a `signature`, or the updater
/// refuses the whole document.
fn platforms_problems(document: &Value) -> Vec<String> {
    let Some(platforms) = document.get("platforms") else {
        return Vec::new();
    };
    let Some(platforms) = platforms.as_object() else {
        return vec!["its platforms are not a map".to_string()];
    };
    let mut problems = Vec::new();
    for (name, entry) in platforms {
        let url = entry.get("url").and_then(Value::as_str);
        match url {
            Some(url) if is_absolute(url) => {}
            Some(url) => problems.push(format!(
                "its {name} entry's address {url:?} is not an absolute URL: the updater refuses the whole map"
            )),
            None => problems.push(format!(
                "its {name} entry has no address: the updater refuses the whole map"
            )),
        }
        if entry.get("signature").and_then(Value::as_str).is_none() {
            problems.push(format!(
                "its {name} entry has no signature text: the updater refuses the whole map"
            ));
        }
    }
    problems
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
    match field(&document, "notes") {
        None | Some(Value::Null) => {}
        Some(Value::String(notes)) => {
            if notes.len() > NOTES_LIMIT {
                problems.push(format!(
                    "its notes are {} bytes, over the {NOTES_LIMIT} the app takes",
                    notes.len()
                ));
            }
        }
        Some(_) => problems.push("its notes are not text".to_string()),
    }
    match field(&document, "pub_date").and_then(Value::as_str) {
        Some(date) if is_rfc3339(date) => {}
        Some(date) => problems.push(format!("its pub_date {date:?} is not an RFC 3339 time")),
        None => problems.push("it has no pub_date".to_string()),
    }
    let entry = document
        .get("platforms")
        .and_then(|platforms| platforms.get(TARGET));
    match entry {
        None => problems.push(format!("it has no {TARGET} entry")),
        Some(entry) => {
            match entry.get("url").and_then(Value::as_str) {
                None | Some("") => {
                    problems.push(format!("its {TARGET} entry has no archive address"))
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
                .is_some_and(|signature| !signature.trim().is_empty())
            {
                problems.push(format!("its {TARGET} entry has no signature"));
            }
        }
    }
    problems.extend(platforms_problems(&document));
    for (pointer, what) in [
        ("/consensflow", "consensflow"),
        ("/consensflow/minimum_system", "consensflow.minimum_system"),
    ] {
        if document
            .pointer(pointer)
            .is_some_and(|held| !held.is_object())
        {
            problems.push(format!(
                "its {what} is not an object, which the app reads as an unreadable minimum"
            ));
        }
    }
    // Each platform's floor reads, as the app reads the one for its own system.
    for key in ["macos", "windows"] {
        if let Some(declared) = document.pointer(&format!("/consensflow/minimum_system/{key}")) {
            if declared.as_str().and_then(numbers).is_none() {
                problems.push(format!(
                    "it declares a {key} minimum that cannot be read ({declared})"
                ));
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
