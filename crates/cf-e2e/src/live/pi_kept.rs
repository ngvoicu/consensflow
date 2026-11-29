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

/// A credential's name, what stands between it and its value, and the value: quoted (`"…"`,
/// also `\"…\"` inside a string) or bare, after a `Bearer`, `Basic` or `Token` word if one is
/// there. Names are a word's end (`OPENAI_API_KEY`, `x-api-key`, `access_token`).
#[allow(clippy::expect_used)]
static NAMED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r#"(?i)(?P<before>(?:access|refresh|token|key|secret|password|passwd|authorization|cookie|credential)"#,
        r#"s?(?:[_\-]?(?:token|key|id))?\\*["']?\s*(?:=>|[:=])\s*"#,
        r#"(?:\\*["'])?(?:(?:bearer|basic|token)\s+)?)"#,
        r#"(?P<value>[^\s,;&"'{}\[\]()<>\\]+)"#,
    ))
    .expect("a pattern")
});

/// The values of the login the run's seed holds, taken out of every kept text by their bytes.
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
/// harness's words.
pub fn masked(text: &str) -> String {
    let held = HELD.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let text = cf_engine::quotable(&without_held(text, &held));
    NAMED
        .replace_all(&text, |found: &regex::Captures<'_>| {
            let value = &found["value"];
            if ["null", "true", "false", "undefined"].contains(&value) {
                found[0].to_owned()
            } else {
                format!("{}{HIDDEN_NAMED}", &found["before"])
            }
        })
        .into_owned()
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
    // The folder is new and the account's alone before anything is written into it.
    let made = crate::door::made_dir(&folder).and_then(|()| super::login::private_folder(&folder));
    if made.is_err() {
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
}
