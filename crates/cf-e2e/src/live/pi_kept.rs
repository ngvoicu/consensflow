//! What a failed step of the run's Pi keeps to explain itself (K4 section 6): what npm said of a
//! failed install, what Pi said of a failed version read (its exit code, its output and its
//! error stream), and what the helper answered of a failed question to Pi (its exit code, its
//! answer and its error stream). Each is kept in a new folder of the run's in the checkout's
//! report folder ([`REPORTS`]), never in the Pi root (which goes with the run) and never beside
//! the login's copy; the run names that folder in a fixed line ([`line`]).
//!
//! Every text is masked before it is written: the values of the login the run's seed holds (its
//! key, or its access token) are taken out by their bytes first ([`hold`]), then the product's own
//! masker of a harness's words runs over it ([`cf_engine::quotable`]: a key or a token of any shape
//! it knows, a credential's name with its value, a URL's user). What is printed of the step is
//! still its fixed sentence alone ([`super::pi_said`]); the kept file is for a person to read.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

/// Where the kit keeps the report of a rig built for the real harnesses, from the checkout's root
/// (as [`super::machine`] keeps a rig's): under its build folder, which a clean takes away.
pub const REPORTS: &str = "app/src-tauri/target/live-reports";

/// What stands in a kept text in place of a value of the run's login.
pub const HIDDEN: &str = "[a value of the run's login, taken out]";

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
    let mut text = text.to_owned();
    for value in HELD.lock().unwrap_or_else(PoisonError::into_inner).iter() {
        text = text.replace(value.as_str(), HIDDEN);
    }
    cf_engine::quotable(&text)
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
    let mut wrote = false;
    for (name, text) in parts {
        let file = folder.join(format!("{step}-{name}.txt"));
        let kept = crate::door::made_file(&file).and_then(|mut made| {
            use std::io::Write as _;
            made.write_all(masked(text).as_bytes())
                .map_err(crate::Error::file("write", &file))
        });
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
}
