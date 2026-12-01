//! No test's `cf` finds the machine's own programs (the reviews of 2026-10-16). A
//! `cf` looks for a harness's CLI in the system's folders of programs last: the ones
//! `CONSENSFLOW_TOOL_FOLDERS` names, else Homebrew's on a Mac. A test that starts the
//! `cf` under test in an environment of its own and leaves the variable out finds the
//! machine's Homebrew `claude` or `codex`, and asks it things; a daemon of the page's
//! tests did. So every source that starts it sets the variable on what it starts, or
//! gives it the environment of a kit that does ([`THROUGH`]), or starts it where it
//! looks for no harness: it only names its path, or runs a window's Codex supervisor
//! on the Codex it is handed, which passes every `CONSENSFLOW_` variable on to that
//! Codex.
//!
//! Set means assigned: an entry of the environment given to a `Command` or a `Run`, or
//! of a list or an object of variables, in the source's own code, and not its
//! comments or its tests, where a name is no assignment (the second reviews of
//! 2026-10-16 took a kit's variable out and left this green on a comment).

use std::fs;
use std::path::Path;

use cf_e2e::checkout;

use crate::Outcome;

/// The words a source starts the `cf` under test by: Rust's two, the CLI goldens'
/// name for it, and the page's tests'.
const STARTS: [&str; 4] = [
    "env!(\"CARGO_BIN_EXE_cf\")",
    "cf::binary()",
    "names.cf",
    "NATIVE_CF",
];

/// The variable each sets.
const VARIABLE: &str = "CONSENSFLOW_TOOL_FOLDERS";

/// The folders of the sources that start programs: the crates, the tools, and the
/// scripts' and the page's tests.
const LOOKED_IN: [&str; 4] = ["crates", "tools", "tests", "app/tests"];

/// What is built, installed or fetched there, not looked in.
const UNSOURCED: [&str; 3] = [".git", "node_modules", "target"];

/// The kit of the suites' homes, whose environment sets the variable.
const SCRATCH: &str = "crates/cf-e2e/src/scratch_home.rs";

/// The rig's, likewise.
const RIG: &str = "crates/cf-e2e/src/rig/install.rs";

/// The sources that name the `cf` under test and set no variable themselves: the
/// kit whose environment their `cf` is given, or none where it looks for no harness.
const THROUGH: [(&str, Option<&str>); 17] = [
    ("app/tests/agents-server.mjs", Some("tests/helpers.mjs")),
    // Its probe names the cf a copy is made of, and starts only cargo.
    ("crates/cf-e2e/src/bundle.rs", None),
    ("crates/cf-e2e/src/daemon.rs", Some(SCRATCH)),
    ("crates/cf-e2e/src/rig/launch.rs", Some(RIG)),
    // It names the folder of the cf under test to a case it runs again, which starts a rig.
    ("crates/cf-e2e/src/rig/nested.rs", Some(RIG)),
    ("crates/cf-e2e/tests/cli/commands.rs", Some(SCRATCH)),
    ("crates/cf-e2e/tests/cli/tool_folders.rs", None),
    ("crates/cf-e2e/tests/daemon/core_daemon.rs", None),
    // Its cf, in a Muse window's shell, asks a listener of the test's for an inbox: no harness.
    ("crates/cf-e2e/tests/live_muse_posture.rs", None),
    // It names the cf a rig is copied from, and starts it in the rig's environment.
    (
        "crates/cf-e2e/tests/regressions/a_cf_a_build_took_away_left_a_window_none.rs",
        Some(RIG),
    ),
    ("crates/cf-e2e/tests/rig/cf_native.rs", Some(SCRATCH)),
    ("crates/cf-e2e/tests/rig/codex_session.rs", None),
    // It names the folder of the cf under test to the cases it runs again, which start a rig.
    ("crates/cf-e2e/tests/rig/layout.rs", Some(RIG)),
    ("crates/cf/tests/cli_goldens/names.rs", None),
    // It only names the cf's path, for the guard to copy; the shells it runs start no harness.
    ("crates/cf/tests/member_guard_shells.rs", None),
    // Its `cf ui` is refused at its start, before it looks for any harness.
    ("crates/cf/tests/ui_refusals.rs", None),
    ("tests/choice.mjs", None),
];

/// The text of a source, as the repository names it.
fn text(file: &str) -> String {
    fs::read(checkout::path(file)).map_or_else(
        |_| String::new(),
        |bytes| String::from_utf8_lossy(&bytes).into_owned(),
    )
}

/// The code of a source, where a variable is set: up to its test module, without its
/// comments, and without the whitespace rustfmt and Prettier lay an entry out across lines
/// with.
///
/// The comments are taken out first, so that a commented-out attribute is none. The test
/// module begins at the first `#[cfg(test)]`, written outside a comment and a quoted text,
/// that stands before an inline `mod`: any other (on a static, in a function, on a `mod`
/// whose body is another file) leaves what follows it the file's own code.
pub(crate) fn code(text: &str) -> String {
    let (uncommented, structure) = without_comments(text);
    let end = structure
        .match_indices("#[cfg(test)]")
        .find(|(at, attribute)| begins_an_inline_module(&structure[at + attribute.len()..]))
        .map_or(uncommented.len(), |(at, _)| at);
    uncommented[..end]
        .lines()
        .filter(|line| !line.trim_start().starts_with('*'))
        .flat_map(|line| line.chars().filter(|character| !character.is_whitespace()))
        .collect()
}

/// `text` twice, each as long as it is: with its comments (`//`, and `/* */` as deep as they
/// nest) blanked, and with the contents of its quoted texts (`"…"`, `r#"…"#`, `'…'`,
/// backticks) blanked too. A line break stays where it is.
fn without_comments(text: &str) -> (String, String) {
    let bytes = text.as_bytes();
    let (mut uncommented, mut structure) = (bytes.to_vec(), bytes.to_vec());
    let blank = |into: &mut Vec<u8>, from: usize, to: usize| {
        for byte in &mut into[from..to] {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
    };
    let at_name =
        |at: usize| at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_');
    let mut at = 0;
    while at < bytes.len() {
        let rest = &bytes[at..];
        if rest.starts_with(b"//") {
            let end = rest
                .iter()
                .position(|&byte| byte == b'\n')
                .map_or(bytes.len(), |end| at + end);
            blank(&mut uncommented, at, end);
            blank(&mut structure, at, end);
            at = end;
        } else if rest.starts_with(b"/*") {
            let (mut depth, mut end) = (0_usize, at);
            while end < bytes.len() {
                if bytes[end..].starts_with(b"/*") {
                    depth += 1;
                    end += 2;
                } else if bytes[end..].starts_with(b"*/") {
                    depth -= 1;
                    end += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    end += 1;
                }
            }
            blank(&mut uncommented, at, end);
            blank(&mut structure, at, end);
            at = end;
        } else if rest[0] == b'r' && !at_name(at) || rest.starts_with(b"br") && !at_name(at) {
            let hashes_at = at + if rest[0] == b'b' { 2 } else { 1 };
            let hashes = bytes[hashes_at..]
                .iter()
                .take_while(|&&byte| byte == b'#')
                .count();
            if bytes.get(hashes_at + hashes) == Some(&b'"') {
                let start = hashes_at + hashes + 1;
                let close = format!("\"{}", "#".repeat(hashes));
                let end = text[start..]
                    .find(&close)
                    .map_or(bytes.len(), |end| start + end);
                blank(&mut structure, start, end);
                at = (end + close.len()).min(bytes.len());
            } else {
                at += 1;
            }
        } else if matches!(rest[0], b'"' | b'\'' | b'`') {
            let quote = rest[0];
            let mut end = at + 1;
            while end < bytes.len() && bytes[end] != quote {
                // A `'` with no partner on its line is a lifetime or an apostrophe.
                if quote == b'\'' && bytes[end] == b'\n' {
                    break;
                }
                end += if bytes[end] == b'\\' { 2 } else { 1 };
            }
            if end < bytes.len() && bytes[end] == quote {
                blank(&mut structure, at + 1, end);
                at = end + 1;
            } else {
                at += 1;
            }
        } else {
            at += 1;
        }
    }
    let said = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).into_owned();
    (said(uncommented), said(structure))
}

/// Whether `rest`, what follows an attribute, is `mod name {`, after the comments, the other
/// attributes and the visibility it may have.
fn begins_an_inline_module(mut rest: &str) -> bool {
    loop {
        rest = rest.trim_start();
        if rest.starts_with("//") {
            rest = rest.split_once('\n').map_or("", |(_, after)| after);
        } else if let Some(attribute) = rest.strip_prefix("#[") {
            let mut depth = 1_usize;
            let Some(end) = attribute.find(|c| {
                depth = match c {
                    '[' => depth + 1,
                    ']' => depth - 1,
                    _ => depth,
                };
                depth == 0
            }) else {
                return false;
            };
            rest = &attribute[end + 1..];
        } else if let Some(visible) = rest.strip_prefix("pub") {
            let visible = visible.trim_start();
            rest = match visible.strip_prefix('(') {
                Some(within) => within.split_once(')').map_or("", |(_, after)| after),
                None => visible,
            };
        } else {
            break;
        }
    }
    rest.strip_prefix("mod ").is_some_and(|named| {
        named
            .trim_start()
            .trim_start_matches(|c: char| c.is_alphanumeric() || c == '_')
            .trim_start()
            .starts_with('{')
    })
}

/// Whether `text` sets the variable: an entry of an environment, `("NAME", …)`
/// or `("NAME".to_owned(), …)`, or of an object, `NAME: …`.
fn sets(text: &str) -> bool {
    let code = code(text);
    [
        format!("(\"{VARIABLE}\","),
        format!("(\"{VARIABLE}\".to_owned(),"),
        format!("{VARIABLE}:"),
    ]
    .iter()
    .any(|entry| code.contains(entry.as_str()))
}

/// Every source of [`LOOKED_IN`] that names the `cf` under test, as the repository
/// names it: a link is no source, and is not followed.
fn starters() -> Result<Vec<String>, cf_e2e::Error> {
    let mut found = Vec::new();
    for folder in LOOKED_IN {
        for file in checkout::files_below(&checkout::path(folder), &UNSOURCED)? {
            if !is_source(&file) {
                continue;
            }
            let named = checkout::relative(&file);
            if STARTS.iter().any(|word| text(&named).contains(word)) {
                found.push(named);
            }
        }
    }
    Ok(found)
}

/// Whether `file` is a source of Rust's or JavaScript's, and a file, not a link.
fn is_source(file: &Path) -> bool {
    let named = ["rs", "mjs", "js"]
        .iter()
        .any(|extension| file.extension().is_some_and(|its| its == *extension));
    named && checkout::is_plain_file(file)
}

#[test]
fn an_assignment_is_an_entry_of_code_and_a_name_in_a_comment_or_a_test_is_none() {
    let forms = [
        "command.env(\"CONSENSFLOW_TOOL_FOLDERS\", \"\");",
        ".var(\"CONSENSFLOW_TOOL_FOLDERS\", \"\")",
        "(\n    \"CONSENSFLOW_TOOL_FOLDERS\".to_owned(),\n    text(&root),\n),",
        "    CONSENSFLOW_TOOL_FOLDERS: join(root, 'system-bin'),",
    ];
    for form in forms {
        assert!(sets(form), "{form}");
    }
    let names = [
        "//! the variable `CONSENSFLOW_TOOL_FOLDERS` is set by the kit",
        " * that takes CONSENSFLOW_TOOL_FOLDERS: a folder of its own",
        "assert_eq!(names, [\"PATH\", \"CONSENSFLOW_TOOL_FOLDERS\"]);",
        "#[cfg(test)]\nmod tests {\n    let env = [(\"CONSENSFLOW_TOOL_FOLDERS\", \"\")];\n}",
    ];
    for name in names {
        assert!(!sets(name), "{name}");
    }
}

#[test]
fn every_source_that_starts_the_cf_under_test_names_a_folder_for_the_systems_programs() -> Outcome {
    let starters = starters()?;
    let unset: Vec<&String> = starters
        .iter()
        .filter(|file| !sets(&text(file)))
        .filter(|file| !THROUGH.iter().any(|(through, _)| through == file))
        .collect();
    assert!(
        unset.is_empty(),
        "these start the cf under test and set no {VARIABLE}, so it finds the machine's Homebrew programs: {unset:?}"
    );
    for (file, kit) in THROUGH {
        assert!(
            starters.iter().any(|starter| starter == file),
            "{file} names the cf under test no longer: take it out of the table"
        );
        if let Some(kit) = kit {
            assert!(
                sets(&text(kit)),
                "{file}'s cf is given {kit}'s environment, which sets no {VARIABLE}"
            );
        }
    }
    Ok(())
}
