//! What a failed step of the run's Pi keeps to explain itself (K4 section 6): what npm said of a
//! failed install, what Pi said of a failed version read (its exit code, its output and its
//! error stream), and what the helper answered of a failed question to Pi (its exit code, its
//! answer and its error stream). Each is kept in a new folder of the run's in the checkout's
//! report folder ([`REPORTS`]), never in the Pi root (which goes with the run) and never beside
//! the login's copy; the run names that folder in a fixed line ([`line`]).
//!
//! Every text is masked before it is written, in three steps ([`masked`]):
//!
//! 1. **By value.** The values of the login the run's seed holds (its key, or its access token,
//!    [`hold`]) are taken out whatever their shape, and however the text breaks them: the text and
//!    each value are compared with the blanks, line breaks (real ones and `\n` written out),
//!    and colour codes taken out of both, and any run of [`PART`] characters of a value (or the
//!    whole of a shorter one) goes with them.
//! 2. **By the product's masker** of a harness's words ([`cf_engine::quotable`]: a key or a token
//!    of any shape it knows, a credential's name with its value, a URL's user).
//! 3. **By name.** What follows a credential's name ([`NAMED`]: `access=`, `"refresh":`,
//!    `x-api-key:`, …) is taken out whatever it looks like; the product's masker keeps a value
//!    that is short or has no digit.
//!
//! What is printed of the step is still its fixed sentence alone ([`super::pi_said`]); the kept
//! file is for a person to read, and it and its folder are the account's alone (on Windows, as a
//! login's copy is: a new file in a folder of the run's, with the permissions that folder
//! gives).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, PoisonError};

use regex::Regex;
use serde_json::Value;

/// Where the kit keeps the report of a rig built for the real harnesses, from the checkout's root
/// (as [`super::machine`] keeps a rig's): under its build folder, which a clean takes away.
pub const REPORTS: &str = "app/src-tauri/target/live-reports";

/// What stands in a kept text in place of a value of the run's login.
pub const HIDDEN: &str = "[a value of the run's login, taken out]";

/// What stands in a kept text in place of the value after a credential's name.
const HIDDEN_NAMED: &str = "[taken out]";

/// The least run of characters of a held value that is taken out on its own: a value cut in
/// pieces, or printed in part.
const PART: usize = 12;

/// A credential's name and what stands between it and its value, and a `Bearer`, `Basic` or
/// `Token` word before a bare one. Names are a word's end (`OPENAI_API_KEY`, `x-api-key`,
/// `access_token`).
#[allow(clippy::expect_used)]
static NAMED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r#"(?i)(?:access|refresh|token|key|secret|password|passwd|authorization|cookie|credential)"#,
        r#"s?(?:[_\-]?(?:token|key|id))?\\*["']?\s*(?:=>|[:=])\s*(?:(?:bearer|basic|token)\s+)?"#,
    ))
    .expect("a pattern")
});

/// The values of the login the run's seed holds, taken out of every kept text.
static HELD: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The folders this process kept a failed step's words in, in order.
static KEPT: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

#[cfg(test)]
std::thread_local! {
    /// The report folder of a test's keeping, in place of the checkout's.
    static REPORTS_OF_A_TEST: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Holds `value`, a value of the login the run's seed copied, to be taken out of every kept text.
pub fn hold(value: &str) {
    if value.is_empty() {
        return;
    }
    let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
    if !held.iter().any(|known| known == value) {
        held.push(value.to_owned());
    }
}

/// `text` as it is kept: the run's login values taken out, then masked as the product masks a
/// harness's words (which withholds what follows its "it said:" where that may hold a
/// credential), then what follows a credential's name.
pub fn masked(text: &str) -> String {
    let held = held();
    without_named(&product_masked(&without_held(text, &held)))
}

/// [`masked`] for a report of many lines (a rig's, a run's evidence, an error): the same steps, the
/// product's masker taken a line at a time, so that its screen of a program's words (which
/// withholds all that follows) takes none of the rest of the report.
pub fn masked_report(text: &str) -> String {
    let held = held();
    let text = without_held(text, &held);
    let lines: Vec<String> = text.split('\n').map(product_masked).collect();
    without_named(&lines.join("\n"))
}

/// An absolute path in a text, after what may stand before one (a `/` followed by another is a
/// URL's, not a path's).
#[allow(clippy::expect_used)]
static ABSOLUTE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(^|[\s"'(\[{,:])((?:~/|/[^/\s"'()\[\]{},;=])[^\s"'()\[\]{},;=]*|[A-Za-z]:[\\/][^\s"'()\[\]{},;=]*)"#)
        .expect("a pattern")
});

/// [`cf_engine::quotable`], the absolute paths left as they are: the product's masker takes a
/// long name with digits for a token, and a report names the folders of the run's by them. A
/// value of the login is taken out before this, and a value after a credential's name after it.
fn product_masked(text: &str) -> String {
    let mut paths = Vec::new();
    let marked = ABSOLUTE.replace_all(text, |found: &regex::Captures<'_>| {
        paths.push(found[2].to_owned());
        format!("{}\u{e000}{}\u{e000}", &found[1], paths.len() - 1)
    });
    let mut masked = cf_engine::quotable(&marked);
    for (at, path) in paths.iter().enumerate() {
        masked = masked.replace(&format!("\u{e000}{at}\u{e000}"), path);
    }
    masked
}

/// The first bytes of a zstd frame, which Codex keeps an older rollout in (`.jsonl.zst`).
const ZSTD: [u8; 4] = [0x28, 0xb5, 0x2f, 0xfd];

/// Copies the record `from` to `to`, new, for a person to read: masked ([`masked_report`], a
/// JSON line by its values, so that it stays one) and the account's alone; one kept compressed is
/// read, masked and compressed again. Nothing leaves that the masker did not read: what is no
/// text, or a compressed one that cannot be read, is not copied. Whether it was.
pub fn copy_record(from: &Path, to: &Path) -> crate::Result<bool> {
    let bytes = crate::door::reads::read(from).map_err(crate::Error::file("read", from))?;
    let compressed =
        bytes.starts_with(&ZSTD) || from.extension().is_some_and(|extension| extension == "zst");
    let plain = if compressed {
        zstd::stream::decode_all(bytes.as_slice()).ok()
    } else {
        Some(bytes)
    };
    let Some(Ok(text)) = plain.map(String::from_utf8) else {
        super::said(&format!(
            "a record that is no text, so that nothing could mask it, was not kept: {}",
            from.file_name().unwrap_or_default().to_string_lossy()
        ));
        return Ok(false);
    };
    let masked: String = text.split_inclusive('\n').map(masked_line).collect();
    let kept = if compressed {
        zstd::stream::encode_all(masked.as_bytes(), 3).map_err(crate::Error::file("write", to))?
    } else {
        masked.into_bytes()
    };
    if let Some(folder) = to.parent() {
        crate::door::make_dir_private(folder)?;
    }
    write_private(to, &kept)?;
    Ok(true)
}

/// `line` of a record, with its end, masked: as the JSON it is where it is some, else as text.
fn masked_line(line: &str) -> String {
    let text = line.strip_suffix('\n').unwrap_or(line);
    let end = &line[text.len()..];
    match serde_json::from_str::<Value>(text) {
        Ok(mut value) if value.is_object() || value.is_array() => {
            mask_value(&mut value);
            format!("{value}{end}")
        }
        _ => format!("{}{end}", masked_report(text)),
    }
}

/// `text` with the run's login values taken out and nothing else: for what identifies a run (a
/// run id, a commit, a case's name, a path of the run's), which a replay or a reader takes back
/// as written. The shape rules of the product's masker take a long name with digits for a token.
pub fn without_login_values(text: &str) -> String {
    without_held(text, &held())
}

/// [`without_login_values`] of every text of `value`.
pub fn without_login_values_in(value: &mut Value) {
    match value {
        Value::String(text) => *text = without_login_values(text),
        Value::Array(items) => items.iter_mut().for_each(without_login_values_in),
        Value::Object(fields) => fields.values_mut().for_each(without_login_values_in),
        _ => {}
    }
}

/// A key of a JSON object that is a credential's name.
#[allow(clippy::expect_used)]
static NAMED_KEY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)(?:access|refresh|token|key|secret|password|passwd|authorization|cookie|credential)",
        r"s?(?:[_\-]?(?:token|key|id))?$",
    ))
    .expect("a pattern")
});

/// Masks every text of `value` ([`masked_report`]), and all the texts of what is under a
/// credential's name, whatever they hold: the numbers and the shape stay.
pub fn mask_value(value: &mut Value) {
    mask_under(value, false);
}

fn mask_under(value: &mut Value, named: bool) {
    match value {
        Value::String(text) => {
            *text = if named {
                HIDDEN_NAMED.to_owned()
            } else {
                masked_report(text)
            };
        }
        Value::Array(items) => items.iter_mut().for_each(|item| mask_under(item, named)),
        Value::Object(fields) => fields
            .iter_mut()
            .for_each(|(key, field)| mask_under(field, named || NAMED_KEY.is_match(key))),
        _ => {}
    }
}

/// Writes `bytes` as the file `path`, the account's alone: made so where it is not there, else
/// written over what it held (a file this made keeps its mode).
pub fn write_private(path: &Path, bytes: &[u8]) -> crate::Result {
    use std::io::Write as _;
    if crate::door::reads::symlink_metadata(path).is_ok() {
        return crate::door::write(path, bytes);
    }
    crate::door::create_new_private(path)?
        .write_all(bytes)
        .map_err(crate::Error::file("write", path))
}

/// The values of the run's login that are held.
fn held() -> Vec<String> {
    HELD.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// `text` with the value after each credential's name taken out, whatever it looks like: a quoted
/// one up to its closing quote (escapes and all, however deep in a string), a block whole, a bare
/// one up to what ends it.
fn without_named(text: &str) -> String {
    let mut kept = String::new();
    let (mut from, mut at) = (0, 0);
    while let Some(name) = NAMED.find_at(text, at) {
        let (start, end) = value_at(text, name.end());
        if end > start {
            kept.push_str(&text[from..start]);
            kept.push_str(HIDDEN_NAMED);
            from = end;
        }
        // The next look begins past the value, and past this name where there is none.
        at = end.max(name.end());
        if at >= text.len() {
            break;
        }
    }
    kept.push_str(&text[from..]);
    kept
}

/// Where the value that begins at `at` of `text` is: from its first character to the one after
/// its last, empty where there is none.
fn value_at(text: &str, at: usize) -> (usize, usize) {
    let rest = &text[at..];
    let slashes = rest.len() - rest.trim_start_matches('\\').len();
    match rest[slashes..].chars().next() {
        Some(quote @ ('"' | '\'')) => {
            let start = at + slashes + quote.len_utf8();
            (start, closing_quote(text, start, quote, slashes))
        }
        Some('{' | '[') if slashes == 0 => (at, end_of_block(text, at)),
        _ => {
            let end = rest
                .find(|c: char| c.is_whitespace() || ",;&\"'{}[]()<>\\".contains(c))
                .map_or(text.len(), |end| at + end);
            (at, end)
        }
    }
}

/// Where the value that begins at `start`, opened by `quote` after `slashes` backslashes, ends:
/// before the backslashes of its closing quote. One that is not closed on its line ends there.
fn closing_quote(text: &str, start: usize, quote: char, slashes: usize) -> usize {
    let mut run = 0;
    for (at, c) in text[start..].char_indices() {
        match c {
            '\n' => return start + at,
            '\\' => run += 1,
            c if c == quote && run % (2 * (slashes + 1)) == slashes => return start + at - slashes,
            _ => run = 0,
        }
    }
    text.len()
}

/// Where the block that begins at `at` ends, after its closing bracket: quoted text is skipped,
/// and one that is not closed ends with its line.
fn end_of_block(text: &str, at: usize) -> usize {
    let mut depth = 0_usize;
    let mut quoted = None;
    let mut escaped = false;
    for (offset, c) in text[at..].char_indices() {
        if let Some(quote) = quoted {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                c if c == quote => quoted = None,
                _ => {}
            }
            continue;
        }
        match c {
            '"' | '\'' => quoted = Some(c),
            '{' | '[' => depth += 1,
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return at + offset + c.len_utf8();
                }
            }
            _ => {}
        }
    }
    text[at..].find('\n').map_or(text.len(), |end| at + end)
}

/// The characters of `text` that are no blank, no line break (a real one, or `\n`, `\r`, `\t`
/// written out, however often escaped) and no colour code, each with where it stands in `text`.
fn squeezed(text: &str) -> Vec<(char, usize, usize)> {
    let mut found = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if c.is_whitespace() {
            continue;
        }
        let rest = &text[at..];
        if c == '\\' {
            let slashes = rest.len() - rest.trim_start_matches('\\').len();
            let after = &rest[slashes..];
            let escape = if after.starts_with(['n', 'r', 't']) {
                Some(slashes + 1)
            } else if after.starts_with("u001b") || after.starts_with("u001B") {
                Some(slashes + 5 + colour_code(&after[5..]))
            } else {
                None
            };
            if let Some(length) = escape {
                while chars.peek().is_some_and(|(next, _)| *next < at + length) {
                    chars.next();
                }
                continue;
            }
        }
        if c == '\u{1b}' {
            let length = 1 + colour_code(&rest[1..]);
            while chars.peek().is_some_and(|(next, _)| *next < at + length) {
                chars.next();
            }
            continue;
        }
        found.push((c, at, at + c.len_utf8()));
    }
    found
}

/// The length of the colour code that follows an escape character (`[0;31m`): nothing where
/// there is none.
fn colour_code(after: &str) -> usize {
    let Some(code) = after.strip_prefix('[') else {
        return 0;
    };
    code.find(|c: char| ('@'..='~').contains(&c))
        .map_or(0, |end| end + 2)
}

/// `text` with every run of a held value in it taken out, whatever breaks it ([`squeezed`]).
fn without_held(text: &str, held: &[String]) -> String {
    let there = squeezed(text);
    let letters: Vec<char> = there.iter().map(|(c, ..)| *c).collect();
    let mut covered = vec![false; there.len()];
    for value in held {
        let value: Vec<char> = squeezed(value).into_iter().map(|(c, ..)| c).collect();
        let part = value.len().min(PART);
        if part == 0 || part > letters.len() {
            continue;
        }
        let parts: HashSet<&[char]> = value.windows(part).collect();
        for (at, window) in letters.windows(part).enumerate() {
            if parts.contains(window) {
                covered[at..at + part].fill(true);
            }
        }
    }
    let mut kept = String::new();
    let (mut from, mut at) = (0, 0);
    while at < there.len() {
        if !covered[at] {
            at += 1;
            continue;
        }
        let start = there[at].1;
        let mut end = there[at].2;
        while at < there.len() && covered[at] {
            end = there[at].2;
            at += 1;
        }
        kept.push_str(&text[from..start]);
        kept.push_str(HIDDEN);
        from = end;
    }
    kept.push_str(&text[from..]);
    kept
}

/// The report folder a keeping writes below: the checkout's, or a test's own.
fn reports() -> PathBuf {
    #[cfg(test)]
    if let Some(folder) = REPORTS_OF_A_TEST.with(|held| held.borrow().clone()) {
        return folder;
    }
    crate::checkout::path(REPORTS)
}

/// Runs `run` with the keepings of this thread below `folder`: a test's.
#[cfg(test)]
pub(crate) fn keeping_in<R>(folder: &Path, run: impl FnOnce() -> R) -> R {
    REPORTS_OF_A_TEST.with(|held| *held.borrow_mut() = Some(folder.to_path_buf()));
    let result = run();
    REPORTS_OF_A_TEST.with(|held| *held.borrow_mut() = None);
    result
}

/// Keeps what the failed `step` (`install`, `version`, `question`) said, a file for each of
/// `parts` (its name and its text), masked, in a new folder of the run's in the report folder,
/// and says where in [`line`]: the folder, or none where nothing could be kept.
pub fn keep(step: &'static str, parts: &[(&'static str, &str)]) -> Option<PathBuf> {
    let folder = reports().join(format!(
        "pi-{step}-{}-{}",
        std::process::id(),
        jiff::Timestamp::now().as_millisecond()
    ));
    // The folder is new, and the account's alone from its first moment.
    if crate::door::made_dir_private(&folder).is_err() {
        return None;
    }
    let mut wrote = false;
    for (name, text) in parts {
        let file = folder.join(format!("{step}-{name}.txt"));
        let kept = super::login::write_private(&file, &masked(text));
        wrote |= kept.is_ok();
    }
    if !wrote {
        return None;
    }
    KEPT.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(folder.clone());
    super::said(&line(&folder));
    Some(folder)
}

/// The folders this process kept a failed step's words in.
pub fn kept() -> Vec<PathBuf> {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// The fixed line that names where a failed step's words are kept: a folder of the checkout's
/// build folder, no path of the account's.
pub fn line(folder: &Path) -> String {
    format!(
        "pi: what the failed step said (npm's output, Pi's exit code and error stream, or the helper's answer) is kept, masked, in {}",
        folder.display()
    )
}

/// A program's end as it is kept: its exit code, then what it wrote on each stream.
pub fn ended(code: Option<i32>, stdout: &str, stderr: &str) -> String {
    format!(
        "exit code: {}\n--- its output\n{stdout}\n--- its error stream\n{stderr}\n",
        code.map_or_else(
            || "none (a signal or a time limit ended it)".to_owned(),
            |code| code.to_string()
        )
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A token-shaped marker and a value of the run's login never reach a kept file; the rest of
    /// what the step said does, and the line says where.
    #[test]
    fn what_a_failed_step_keeps_holds_no_token_and_no_value_of_the_runs_login() {
        const MARK: &str = "sk-T2459MARKabcdefghij0123";
        const LOGIN: &str = "pi-access-T2459-held";
        let folder = crate::door::made("t-").unwrap();
        hold(LOGIN);
        let words = format!(
            "npm ERR! code E404\nAuthorization: Bearer {MARK}\nkey={MARK}\nthe login {LOGIN}\n"
        );
        let (kept, said) = crate::live::capturing(|| {
            keeping_in(folder.path(), || {
                keep("install", &[("npm", &ended(Some(7), &words, &words))])
            })
        });
        let at = kept.unwrap();
        assert!(at.starts_with(folder.path()), "{}", at.display());
        assert_eq!(said, [line(&at)]);
        let text = std::fs::read_to_string(at.join("install-npm.txt")).unwrap();
        assert!(
            text.contains("exit code: 7") && text.contains("npm ERR! code E404"),
            "{text}"
        );
        assert!(
            !text.contains("T2459MARK") && !text.contains(LOGIN),
            "{text}"
        );
        assert!(super::kept().contains(&at));
    }

    /// T-2462 finding 18, the check's two shapes the product's masker leaves: a long value with no
    /// digit in it after `access=`, and a short one after `"refresh":`.
    #[test]
    fn a_value_after_a_credentials_name_is_taken_out_whatever_its_shape() {
        for (text, value) in [
            (
                "access=TMARKabcdefghijklmnopqrstuvwxyzAB",
                "TMARKabcdefghijklmnopqrstuvwxyzAB",
            ),
            (r#""refresh": "T2462MARKshort""#, "T2462MARKshort"),
            (r#"{"refresh":"ab12","expires":1}"#, "ab12"),
            (
                r#"\"access_token\":\"zz-escaped-quoted\""#,
                "zz-escaped-quoted",
            ),
            ("OPENAI_API_KEY=short1", "short1"),
            ("x-api-key: plainword", "plainword"),
            ("Authorization: Token plainword", "plainword"),
            ("password:\n  plainword", "plainword"),
        ] {
            let kept = masked(text);
            assert!(!kept.contains(value), "{text:?} kept {kept:?}");
        }
        // What says why the step failed stays.
        for text in [
            "npm ERR! code E404",
            "exit code: 7",
            "refresh failed with status 401",
            r#"{"ok":false,"error":"no models"}"#,
        ] {
            assert_eq!(masked(text), text);
        }
    }

    /// T-2462 finding 18: the run's own login values are taken out by what they are, not by their
    /// shape: cut by a line break (a real one, or one written as `\n`), by a colour code, or
    /// printed in part.
    #[test]
    fn a_value_of_the_runs_login_is_taken_out_however_it_is_broken() {
        const HELD: &str = "zq-held-value-with-no-shape-QRSTUV";
        hold(HELD);
        let (first, second) = HELD.split_at(20);
        for text in [
            format!("{first}\n{second}"),
            format!("{first}\r\n    {second}"),
            format!("{first}\\n{second}"),
            format!("{first}\x1b[0m{second}"),
            format!("{}\n{}", &HELD[..30], &HELD[30..]),
            format!("only {} was said", &HELD[4..22]),
        ] {
            let kept = masked(&text);
            for part in [first, second, &HELD[4..22], &HELD[30..]] {
                assert!(!kept.contains(part), "{text:?} kept {kept:?}");
            }
        }
        assert_eq!(masked("held no value at all"), "held no value at all");
    }

    /// T-2471 finding 6: the whole value goes, not its first word. A quoted value ends at its
    /// closing quote, escapes and all, at any depth of a string inside a string; a block goes
    /// whole; a value spelt `null` is masked like any other; an unterminated one goes to the end
    /// of its line.
    #[test]
    fn a_named_value_is_taken_out_whole() {
        for (text, value) in [
            (r#"password="two small words""#, "small words"),
            (r#""secret": "he said \"hi there\" twice""#, "twice"),
            (r#"\"refresh\":\"first second third\""#, "third"),
            ("cookie: 'name value'", "value"),
            (r#""access_token": "null""#, "null"),
            ("access: undefined", "undefined"),
            (
                r#""credential": {"a": "x y", "b": ["p q"]}, "ok": 1"#,
                "p q",
            ),
            (r#""secret": ["one two", "three four"]"#, "three"),
            ("password=\"abc def", "def"),
        ] {
            let kept = masked(text);
            assert!(!kept.contains(value), "{text:?} kept {kept:?}");
        }
        let kept = masked("password=\"abc def\nthe next line stays");
        assert!(kept.contains("the next line stays"), "{kept}");
        let kept = masked(r#""secret": "gone", "ok": "stays""#);
        assert_eq!(kept, r#""secret": "[taken out]", "ok": "stays""#);
    }

    /// T-2462 finding 18: what a failed step keeps is the account's alone.
    #[cfg(unix)]
    #[test]
    fn a_kept_file_and_its_folder_are_private_to_the_account() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = crate::door::made("t-").unwrap();
        let (kept, _) = crate::live::capturing(|| {
            keeping_in(folder.path(), || {
                keep("version", &[("pi", "said something")])
            })
        });
        let at = kept.unwrap();
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&at), 0o700, "{}", at.display());
        assert_eq!(mode(&at.join("version-pi.txt")), 0o600);
    }

    /// T-2471 finding 1: a harness's record copied out for a person is masked and private.
    #[test]
    fn a_record_copied_out_is_masked_and_private() {
        const HELD: &str = "zq-record-held-value-with-no-shape";
        hold(HELD);
        let folder = crate::door::made("t-").unwrap();
        let from = folder.path().join("session.jsonl");
        crate::door::write(
            &from,
            format!("{{\"said\":\"{HELD}\",\"refresh\":\"a b\"}}\n"),
        )
        .unwrap();
        let to = folder.path().join("kept/session.jsonl");
        copy_record(&from, &to).unwrap();
        let kept = std::fs::read_to_string(&to).unwrap();
        assert!(!kept.contains(HELD) && !kept.contains("a b"), "{kept}");
        serde_json::from_str::<serde_json::Value>(kept.trim()).expect("a record still");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&to).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    /// The product's masker leaves an absolute path as it is, and nothing else: a URL's user is
    /// masked, and a value after a credential's name even where it looks like a path.
    #[test]
    fn a_report_keeps_its_paths_and_no_more() {
        for path in [
            "/private/var/folders/5f/cy8ywl5d2_z_1g1zcn45g7gr0000gn/T/h-PXom8l/pi-install-12741-1795959644202",
            "~/Projects/cy8ywl5d2_z_1g1zcn45g7gr0000gn/x",
            r"C:\Users\cy8ywl5d2z1g1zcn45g7gr0000gn\x",
        ] {
            let said = format!("kept, masked, in {path}");
            assert_eq!(masked_report(&said), said);
        }
        let said =
            masked_report("see https://someone:hunter2pass@example.test/x and refresh=/abcdef");
        assert!(
            !said.contains("hunter2pass") && !said.contains("abcdef"),
            "{said}"
        );
    }

    /// T-2473: a record kept compressed is read, masked and compressed again; one that is no
    /// text, compressed or not, is not copied at all: nothing leaves that the masker did not
    /// read.
    #[test]
    fn a_compressed_record_is_masked_inside_and_what_is_no_text_is_not_copied() {
        const HELD: &str = "zq-compressed-held-value-with-no-shape";
        hold(HELD);
        let folder = crate::door::made("t-").unwrap();
        let line = format!("{{\"type\":\"tool\",\"output\":\"said {HELD}\"}}\n");
        let from = folder.path().join("rollout-x.jsonl.zst");
        crate::door::write(&from, zstd::stream::encode_all(line.as_bytes(), 3).unwrap()).unwrap();
        let to = folder.path().join("kept/rollout-x.jsonl.zst");
        assert!(copy_record(&from, &to).unwrap());
        let kept = std::fs::read(&to).unwrap();
        let text = String::from_utf8(zstd::stream::decode_all(kept.as_slice()).unwrap()).unwrap();
        assert!(
            text.contains("\"type\":\"tool\"") && !text.contains(HELD),
            "{text}"
        );
        for (name, bytes) in [
            ("image.png", vec![0xff_u8, 0xfe, 0x00, 0x01]),
            ("broken.jsonl.zst", vec![0x28_u8, 0xb5, 0x2f, 0xfd, 0x00]),
            (
                "packed.zst",
                zstd::stream::encode_all([0xff_u8, 0xfe].as_slice(), 3).unwrap(),
            ),
        ] {
            let from = folder.path().join(name);
            crate::door::write(&from, bytes).unwrap();
            let to = folder.path().join("kept").join(name);
            assert!(!copy_record(&from, &to).unwrap(), "{name}");
            assert!(!to.exists(), "{name} was copied");
        }
    }
}
