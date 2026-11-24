//! The shape of an update document, as the updater reads it: ONE function, compiled by the
//! publisher (which validates each document before it is written) and by the app (whose
//! `validate_release` takes a document only if this finds nothing wrong with it), so the two cannot
//! disagree about it. It depends on `serde_json::Value` and the standard library alone.
//!
//! What the updater's own deserialization (`tauri_plugin_updater::RemoteRelease`) refuses, as this
//! holds it: the release's version is under `version`, or under its alias `name`, never both
//! (serde reports the duplicate); it is text; `notes` and `pub_date` are text or null, the date in
//! RFC 3339; `platforms`, where present, is a map of objects that each hold an `url` that is an
//! absolute URL and a `signature` that is text; a top-level `url`, where present, is such a URL
//! and `signature` text. An address is an absolute URL by the WHATWG rules the updater's `url`
//! crate applies to the schemes `http` and `https`: a host that is not empty, a port that is a
//! number up to 65535, no stray characters.
//!
//! The app's test holds this to the updater's own parsing over every case of
//! `tests/fixtures/feed-validity/cases.json`, and the publisher's holds the same cases.

use serde_json::Value;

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

/// Why `url` is not an absolute URL the updater takes, or none where it is one.
pub fn url_problem(url: &str) -> Option<String> {
    let Some((scheme, rest)) = url.split_once(':') else {
        return Some("it has no scheme".into());
    };
    let mut letters = scheme.chars();
    let scheme_ok = letters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic())
        && letters.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    if !scheme_ok {
        return Some("its scheme is not one".into());
    }
    if url
        .chars()
        .any(|c| c.is_control() || c == ' ' || c == '\\' && scheme_is_web(scheme))
    {
        return Some("it has a control character, a space or a backslash".into());
    }
    if !scheme_is_web(scheme) {
        // Other schemes are opaque to this check: the archive's address is held to https alone.
        return None;
    }
    let Some(after) = rest.strip_prefix("//") else {
        return Some("it has no host".into());
    };
    let end = after.find(['/', '?', '#']).unwrap_or(after.len());
    let authority = &after[..end];
    let host_and_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, tail)| tail);
    let (host, port) = if let Some(inside) = host_and_port.strip_prefix('[') {
        match inside.split_once(']') {
            Some((host, "")) => (host, None),
            Some((host, tail)) => match tail.strip_prefix(':') {
                Some(port) => (host, Some(port)),
                None => return Some("its address has text after the bracketed host".into()),
            },
            None => return Some("its bracketed host is not closed".into()),
        }
    } else {
        match host_and_port.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (host_and_port, None),
        }
    };
    if host.is_empty() {
        return Some("its host is empty".into());
    }
    if host.chars().any(|c| {
        matches!(c, '<' | '>' | '^' | '|' | '%' | '@' | '[' | ']')
            && !host_and_port.starts_with('[')
    }) {
        return Some("its host holds a character a host cannot".into());
    }
    if let Some(port) = port {
        if !port.is_empty() {
            let numeric = port.bytes().all(|b| b.is_ascii_digit());
            match port.parse::<u64>() {
                Ok(number) if numeric && number <= 65535 => {}
                _ => return Some(format!("its port {port:?} is not a port (0 to 65535)")),
            }
        }
    }
    None
}

fn scheme_is_web(scheme: &str) -> bool {
    matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https")
}

/// What is wrong with the shape of `document`, as the updater reads it: every problem, as a
/// sentence. The document is a JSON object.
pub fn shape_problems(document: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    let Some(object) = document.as_object() else {
        return vec!["it is not a JSON object".to_string()];
    };
    match (object.get("version"), object.get("name")) {
        (Some(_), Some(_)) => problems.push(
            "it holds both `version` and `name`, which the updater reads as one field twice and refuses"
                .to_string(),
        ),
        (Some(Value::String(_)), None) | (None, Some(Value::String(_))) => {}
        (Some(_), None) | (None, Some(_)) => {
            problems.push("its version is not text, which the updater refuses".to_string());
        }
        (None, None) => {}
    }
    match object.get("notes") {
        None | Some(Value::Null | Value::String(_)) => {}
        Some(_) => problems.push("its notes are not text".to_string()),
    }
    match object.get("pub_date") {
        None | Some(Value::Null) => {}
        Some(Value::String(date)) if is_rfc3339(date) => {}
        Some(Value::String(date)) => {
            problems.push(format!("its pub_date {date:?} is not an RFC 3339 time"));
        }
        Some(_) => problems.push("its pub_date is not text".to_string()),
    }
    match object.get("signature") {
        None | Some(Value::Null | Value::String(_)) => {}
        Some(_) => problems.push("its top-level signature is not text".to_string()),
    }
    match object.get("url") {
        None | Some(Value::Null) => {}
        Some(Value::String(url)) => {
            if let Some(why) = url_problem(url) {
                problems.push(format!(
                    "its top-level url {url:?} is not an absolute URL ({why}): the updater refuses the whole document"
                ));
            }
        }
        Some(_) => problems.push(
            "its top-level url is not text: the updater refuses the whole document".to_string(),
        ),
    }
    match object.get("platforms") {
        None | Some(Value::Null) => {
            if object.get("url").is_none_or(Value::is_null)
                || object.get("signature").is_none_or(Value::is_null)
            {
                problems.push(
                    "it has neither platforms nor the url and signature the updater falls back to"
                        .to_string(),
                );
            }
        }
        Some(Value::Object(platforms)) => {
            for (name, entry) in platforms {
                match entry.get("url").and_then(Value::as_str) {
                    Some(url) => {
                        if let Some(why) = url_problem(url) {
                            problems.push(format!(
                                "its {name} entry's address {url:?} is not an absolute URL ({why}): the updater refuses the whole map"
                            ));
                        }
                    }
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
        }
        Some(_) => problems.push("its platforms are not a map".to_string()),
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_address_is_held_to_what_a_url_is() {
        for good in [
            "https://github.com/ngvoicu/consensflow/releases/download/v1/a.app.tar.gz",
            "http://localhost:8080/x",
            "https://user@example.com:443/p?q#f",
            "https://[::1]:8080/",
            "https://example.com:/p",
            "mailto:someone@example.com",
        ] {
            assert_eq!(url_problem(good), None, "{good}");
        }
        for bad in [
            "relative/path",
            "/absolute/path",
            "https:///no-host",
            "https://",
            "https://:443/p",
            "https://example.com:65536/p",
            "https://example.com:80a/p",
            "https://exa mple.com/",
            "https:example.com",
            "1http://x/",
            "https://[::1/",
        ] {
            assert!(url_problem(bad).is_some(), "{bad}");
        }
    }

    #[test]
    fn the_shape_of_a_document_is_the_updaters() {
        let good = json!({"version":"1.0.0","notes":"n","pub_date":"2026-01-01T00:00:00Z",
            "platforms":{"darwin-aarch64":{"url":"https://github.com/x","signature":"s"}}});
        assert_eq!(shape_problems(&good), Vec::<String>::new());
        let mut named = good.clone();
        named["name"] = json!("1.0.0");
        assert_eq!(shape_problems(&named).len(), 1);
        let mut numeric = good.clone();
        numeric["url"] = json!(5);
        assert_eq!(shape_problems(&numeric).len(), 1);
        let mut empty_host = good.clone();
        empty_host["platforms"]["windows-x86_64"] =
            json!({"url":"https:///setup.exe","signature":"s"});
        assert_eq!(shape_problems(&empty_host).len(), 1);
        let mut port = good.clone();
        port["platforms"]["windows-x86_64"] =
            json!({"url":"https://example.com:65536/setup.exe","signature":"s"});
        assert_eq!(shape_problems(&port).len(), 1);
    }
}
