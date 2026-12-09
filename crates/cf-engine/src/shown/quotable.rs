//! The reason a harness's model list failed, as it may be kept and told outside a screen.
//!
//! A reason is the harness's own description and, where it started a program that loads code of
//! the human's (Pi: its extensions and packages), after [`IT_SAID`] the words of that program:
//! what Pi's error stream held, what `pi update --models` said, the `error` of Pi's refusal.
//! Those words can carry what the program was given (an extension's error that echoes a header,
//! a package's URL), and they are kept in the ledger, which the page reads, and told in the
//! note of a chief whose model is gone.
//!
//! **A reason with no mark is ConsensFlow's, or another harness's own words, and is masked as
//! a note masks** ([`mask`]): the login, key and billing messages of Claude Code, Codex, Devin
//! and Muse tell the user what to do (`Invalid API key · Please run /login`, `Not logged in.
//! Run `devin auth login``, `No Meta credentials were found. Run `muse login``) and are not
//! looked at as a program's words (the third reading of T-1270, F9: the rule of a screen,
//! applied to them, withheld each of those).
//!
//! **The words after the mark are screened whole, and cut after** (F2 of the third reading).
//! Line by line, a value that ran over lines had its first line withheld and its continuations
//! kept, and a cut to the last lines made before the look took the line that named a
//! credential and left the lines of its value. So the block is taken as one text, **every
//! line of it, a stack frame among them** (T-1276, `frame-label-continuation`: `at password:
//! correct (native)` is a frame by its shape and the label of the lines below it by its words),
//! and if anything in it may hold a credential, **none of it is quoted** and [`WORDS_WITHHELD`]
//! stands in its place. A frame ([`FRAME`]: `at fn (file:1:2)`, `at file:1:2`,
//! `at fn (<anonymous>)`; prose that begins with `at` is none) is set aside from what is
//! quoted, not from what is looked at; and the lines that are no frame are looked at on their
//! own as well, for a name or a token the wrap cut in two around a frame is whole only without
//! it (`s` / `at load (native)` / `k-fake…`). The description before the mark, the exit code in it and
//! the names of what Pi was loading are kept. Only a block that passed is cut, to its last
//! [`QUOTE_LINES`] lines that are no frame within [`QUOTE_CHARS`] characters, and masked.
//!
//! What may hold a credential is the screens' own rule on the lines as one text
//! ([`screen::withheld`]: a secret-like word on any line, a token's beginning, a key's body, a
//! value in groups, whatever the wrap does to them) and a credential's name with a value after
//! it **whatever the value is** ([`screen::names_a_value`]: `key: abc`, `"secret": "a b"`,
//! `API_KEY=…`, `token:` and the value below, in any case, the name cut by a line or written in
//! percent signs). The cost is the blocks that name a credential and hold none
//! (`Invalid key: expected string`, `OPENAI_API_KEY is not set`): they are left out whole, with
//! the description and the code, and [`WORDS_WITHHELD`] says where to read them. No list of the
//! harmless hints is kept, and no value is left to the masker for being too short for it: the
//! joint review T-1322 found `key: abc`, `password` then `hunter22`, and `Authentication failed`
//! then `hunter22` quoted by a policy that did, and a hint and a block that holds a secret
//! differ in where their words came from, which text does not show.
//! Nothing before the first mark can be a program's, so a forged mark among its words only
//! makes the block longer.

use std::sync::LazyLock;

use cf_proto::models::IT_SAID;
use regex::Regex;

use super::mask::mask;
use super::screen;

/// What stands in place of the words of a program that may hold a credential.
pub use cf_proto::models::WORDS_WITHHELD;

/// The most lines of the words of a program that are quoted: the last ones.
const QUOTE_LINES: usize = 4;
/// The most characters they take; the rest is cut and says so.
const QUOTE_CHARS: usize = 600;

/// A line of a stack, which is never quoted: Node's `at name (file:line:column)`, `at
/// file:line:column`, `at name (<anonymous>)`, `at name (native)` and `at async Promise.all (index 0)`. A line that begins with
/// `at` and is none of these is prose, and is looked at with the rest: it may be the label of
/// the value below it.
#[allow(clippy::expect_used)]
static FRAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^at\s.*(?::\d+:\d+\)?|\(<anonymous>\)|\(native\)|\(index \d+\))$")
        .expect("a pattern")
});

/// Whether `lines`, taken as one text, may hold a credential.
fn may_hold_a_credential(lines: &[&str]) -> bool {
    let rows: Vec<String> = lines.iter().map(|line| (*line).to_owned()).collect();
    screen::withheld(&rows, None).is_some() || screen::names_a_value(lines)
}

/// `reason` as it may be kept and told: masked, and where it carries the words of a program
/// after [`IT_SAID`], those screened whole and then cut (see the module). The lines of the words
/// that are quoted stand on lines of their own, joined with `\n`.
pub fn quotable(reason: &str) -> String {
    let Some((own, program)) = reason.split_once(IT_SAID) else {
        return mask(reason).text;
    };
    let own = mask(own).text;
    match said(program) {
        Some(said) => format!("{own}{IT_SAID}{said}"),
        None => own,
    }
}

/// The words of a program, screened whole before they are cut: none where it said nothing that
/// is quoted, [`WORDS_WITHHELD`] where anything it said may hold a credential, else its last
/// lines, masked.
fn said(program: &str) -> Option<String> {
    let lines: Vec<&str> = program
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    // A frame is never quoted, but it is looked at: `at password: correct (native)` is the
    // label of the lines below it as much as any line (T-1276, `frame-label-continuation`).
    let quoted: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|line| !FRAME.is_match(line))
        .collect();
    if quoted.is_empty() {
        return None;
    }
    // Looked at twice where there are frames: with them, for one may be the label of the lines
    // below it, and without them, so that a name or a token the wrap cut in two around a frame
    // is whole at the join (T-1276, `frame-wrapped-token`: `s` / `at load (native)` / `k-fake…`).
    let holds = may_hold_a_credential(&lines)
        || (quoted.len() < lines.len() && may_hold_a_credential(&quoted));
    if holds {
        return Some(WORDS_WITHHELD.to_owned());
    }
    let kept = &quoted[quoted.len().saturating_sub(QUOTE_LINES)..];
    let joined = mask(&kept.join("\n")).text;
    Some(match joined.char_indices().nth(QUOTE_CHARS) {
        Some((cut, _)) => format!("{}…", &joined[..cut]),
        None => joined,
    })
}

/// What stands in place of a busy model's reason that may hold a credential.
pub(crate) const BUSY_WORDS_WITHHELD: &str =
    "its harness's words withheld: they may hold a credential";

/// The reason a harness gave of its busy model (`Quota::Busy`'s, T-1112) as the member's
/// activity text and its requester's note tell it: as it was, or [`BUSY_WORDS_WITHHELD`] where
/// anything in it may hold a credential. It is a provider's words a harness passed on, which can
/// echo what the request carried, so it takes the screen of a program's words ([`said`]), whole
/// and with no cut, and not the masker alone (the issue
/// `a-busy-note-can-carry-a-short-token-or-a-split-url-password`): a labelled value too short
/// for the masker (Pi's `issuer_token: …` in a 503's words) and a URL whose password went to
/// the next line (Claude Code's reader joins an error's text blocks with a newline) are
/// withheld (the screen looks at the lines joined with nothing too). A reason the screen passes
/// is told masked, as [`said`] tells the words it passes: what the masker alone takes (a request
/// id of Anthropic's 529 and 500 bodies, a dated model id) is `[masked]` in a reason that stays
/// legible, not a reason withheld whole (T-2692).
pub fn busy_reason(because: &str) -> String {
    let lines: Vec<&str> = because
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if may_hold_a_credential(&lines) {
        BUSY_WORDS_WITHHELD.to_owned()
    } else {
        mask(because).text
    }
}

#[cfg(test)]
mod tests;
