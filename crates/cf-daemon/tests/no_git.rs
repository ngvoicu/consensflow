//! A source test: ConsensFlow does nothing with git. It spawns no git, writes no row of the
//! dormant copy, landing and feature tables a 3.0.7 ledger still holds (nor a task's
//! `feature_id`), and deletes nothing on disk in the name of a copy. The agents manage git themselves; every window opens in the project's
//! folder.
//!
//! Read from the text of the product's sources: inline `#[cfg(test)] mod …` blocks, comment
//! lines, files named `tests.rs` or `testing.rs`, and files under a `tests/` or `testing/`
//! folder are no product. Each match is told with its file, its line and its text.

#![allow(clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};

use regex::Regex;

/// (a) What spawns git, or finds one to spawn.
const SPAWNING_GIT: [&str; 11] = [
    "Command::new(\"git\")",
    "Command::new(git",
    "on_path(\"git\"",
    "\"/usr/bin/git\"",
    "xcode-select",
    "git.exe",
    "run_git",
    "\"worktree\"",
    "\"--ff-only\"",
    "\"merge-base\"",
    "\"rev-parse\"",
];

/// (b) The tables of a copy, a landing and a feature: dormant, never written.
const DORMANT: [&str; 7] = [
    "copy",
    "landing_attempt",
    "landing_proposal",
    "feature",
    "feature_landing",
    "feature_check",
    "feature_check_delivery",
];

/// (c) Where a deletion on disk is the product's own and no copy's, with why.
const DELETES_ALLOWED: [(&str, &str); 1] = [(
    "crates/cf-daemon/src/page/viewer/copies/",
    "the specs viewer's own copies of an opened page under <home>/tmp/specs-open, swept after \
     a day: no git copy",
)];

/// Every product crate's sources, the end-to-end rig's aside, and the app's.
fn product_roots(root: &Path) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for entry in fs::read_dir(root.join("crates")).expect("the crates") {
        let crate_dir = entry.expect("a crate").path();
        if crate_dir.file_name().is_some_and(|name| name != "cf-e2e") {
            roots.push(crate_dir.join("src"));
        }
    }
    roots.sort();
    roots.push(root.join("app/src-tauri/src"));
    roots
}

#[test]
fn no_product_code_spawns_git() {
    let root = root();
    let roots = product_roots(&root);
    let first_argument = Regex::new(r#"\(\s*"git"\s*[,)]"#).expect("a pattern");
    let mut found = Vec::new();
    let read = each_line(&roots, |name, number, line| {
        if SPAWNING_GIT.iter().any(|pattern| line.contains(pattern))
            || first_argument.is_match(line)
        {
            found.push(format!("{name}:{number}: {}", line.trim()));
        }
    });
    assert!(read > 300, "the sources were read: {read}");
    assert_eq!(found, Vec::<String>::new(), "the product spawns no git");
}

/// No product source writes a dormant row, moves a session's copy or a task's feature; the
/// ledger's own sources replace no row.
#[test]
fn the_ledger_writes_no_copy_or_landing_row() {
    let root = root();
    let ledger = root.join("crates/cf-ledger/src");
    let copy_id = Regex::new(r"(?i)\bcopy_id\s*=").expect("a pattern");
    let mut found = Vec::new();
    let mut read = 0;
    let mut ledger_read = 0;
    for dir in product_roots(&root) {
        for file in sources(&dir) {
            let name = relative(&root, &file);
            let text = product_text(&fs::read_to_string(&file).expect("a source"));
            read += 1;
            let in_ledger = dir == ledger;
            ledger_read += usize::from(in_ledger);
            for (number, statement) in strings(&text) {
                let words = words(&statement);
                let tables = written(&words);
                let writes = |table: &str| tables.iter().any(|written| written == table);
                let dormant = tables.iter().any(|table| DORMANT.contains(&table.as_str()));
                let session_moved = writes("participant") && copy_id.is_match(&statement);
                let feature_moved = writes("task") && words.iter().any(|word| word == "FEATURE_ID");
                if dormant || session_moved || feature_moved || (in_ledger && replacing(&words)) {
                    found.push(format!("{name}:{number}: {statement}"));
                }
            }
        }
    }
    assert!(read > 300, "the product's sources were read: {read}");
    assert!(
        ledger_read > 50,
        "the ledger's sources were read: {ledger_read}"
    );
    assert_eq!(
        found,
        Vec::<String>::new(),
        "no row of a copy, a landing or a feature is written, no session's copy or task's \
         feature moved, no ledger row replaced"
    );
}

#[test]
fn nothing_on_disk_is_deleted_for_a_copy() {
    let root = root();
    let roots = ["cf-engine", "cf-ledger", "cf-daemon"]
        .map(|name| root.join("crates").join(name).join("src"));
    let mut found = Vec::new();
    each_line(&roots, |name, number, line| {
        let allowed = DELETES_ALLOWED
            .iter()
            .any(|(place, _why)| name.starts_with(place));
        if !allowed && (line.contains("join(\"copies\")") || line.contains("remove_dir_all")) {
            found.push(format!("{name}:{number}: {}", line.trim()));
        }
    });
    assert_eq!(found, Vec::<String>::new(), "nothing on disk is deleted");
}

#[test]
fn a_test_module_and_a_comment_are_no_product() {
    let text = "fn a() { run_git(); }\n\
                // run_git in a comment\n\
                #[cfg(test)]\n\
                mod tests {\n    fn b() {\n        run_git();\n    }\n}\n\
                fn c() { \"worktree\" }\n";
    let kept = product_text(text);
    let lines: Vec<&str> = kept.lines().collect();
    assert_eq!(lines.len(), 9, "the lines keep their numbers");
    assert!(lines[0].contains("run_git"));
    assert_eq!(lines[1], "");
    assert!(lines[2..8].iter().all(|line| line.is_empty()), "{lines:?}");
    assert!(lines[8].contains("worktree"));
    // A module of its own file is one line.
    let kept = product_text("#[cfg(test)]\nmod tests;\nfn d() { run_git(); }\n");
    assert!(kept
        .lines()
        .nth(2)
        .is_some_and(|line| line.contains("run_git")));
}

/// A brace in a string, a byte string, a raw string, a char, a line comment or a nested block
/// comment of a test module neither ends it early nor keeps it open: the product after it is
/// read, and the test code in it is not.
#[test]
fn a_test_module_ends_at_its_own_brace_whatever_its_text_holds() {
    for inside in [
        "let a = \"}\";",
        "let a = \"{\";",
        "let a = \"\\\"}\";",
        "let a = b\"}\";",
        "let a = r#\"} \"{ \"#;",
        "let a = br\"}\";",
        "let a = '}';",
        "let a = '{';",
        "let a = '\\'';",
        "fn f<'a>(x: &'a str) -> &'a str { x }",
        "// }",
        "/* } /* { */ } */",
    ] {
        let text = format!(
            "#[cfg(test)]\nmod tests {{\n    {inside}\n    fn b() {{ run_git(); }}\n}}\nfn c() {{ run_git(); }}\n"
        );
        let kept = product_text(&text);
        let lines: Vec<&str> = kept.lines().collect();
        assert_eq!(lines.len(), 6, "{inside}: the lines keep their numbers");
        assert!(
            lines[..5].iter().all(|line| line.is_empty()),
            "{inside}: the module is blanked: {lines:?}"
        );
        assert!(
            lines[5].contains("run_git"),
            "{inside}: the product after it is read: {lines:?}"
        );
    }
}

/// Every table a source string writes is told, not only its first: a batch of statements in
/// one string writes each table it names.
#[test]
fn each_write_of_a_batch_is_told() {
    assert_eq!(
        written(&words(
            "UPDATE task SET state = 'open' WHERE id = ?1; INSERT INTO feature (task_id) VALUES (?1);
             DELETE FROM feature_check WHERE feature_id = ?1"
        )),
        ["task", "feature", "feature_check"].map(String::from).to_vec()
    );
    assert_eq!(
        written(&words("SELECT * FROM feature")),
        Vec::<String>::new()
    );
}

#[test]
fn a_statement_is_told_by_its_words_however_it_is_laid_out() {
    for (statement, table) in [
        ("INSERT INTO copy (id) VALUES (1)", Some("copy")),
        (
            "insert or replace into landing_attempt (id) values (1)",
            Some("landing_attempt"),
        ),
        (
            "REPLACE INTO landing_proposal VALUES (1)",
            Some("landing_proposal"),
        ),
        ("UPDATE OR REPLACE copy\n   SET id = ?", Some("copy")),
        (
            "UPDATE\n\"participant\" SET copy_id = 1",
            Some("participant"),
        ),
        ("DELETE FROM copy WHERE id = ?", Some("copy")),
        (
            "WITH x AS (SELECT 1) UPDATE copy SET busy = NULL",
            Some("copy"),
        ),
        ("UPDATE project SET copies = 1", Some("project")),
        ("SELECT * FROM copy", None),
        ("a copy is written once", None),
    ] {
        assert_eq!(
            written(&words(statement)).first().map(String::as_str),
            table,
            "{statement}"
        );
    }
    assert!(replacing(&words("INSERT OR REPLACE INTO t VALUES (1)")));
    assert!(replacing(&words("replace into t values (1)")));
    assert!(replacing(&words("UPDATE OR REPLACE t SET a = 1")));
    assert!(!replacing(&words("SELECT replace(name, 'a', 'b') FROM t")));
    let found = strings("fn f() {\n    let a = \"one\";\n    // \"not this\"\n    let b = r#\"two\n  lines\"#;\n}\n");
    assert_eq!(
        found,
        vec![(2, "one".to_owned()), (4, "two lines".to_owned())]
    );
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn relative(root: &Path, file: &Path) -> String {
    file.strip_prefix(root)
        .expect("under the root")
        .to_string_lossy()
        .replace('\\', "/")
}

/// Calls `each` with every product line under the roots (file, line number from 1, text);
/// answers how many files were read.
fn each_line(roots: &[PathBuf], mut each: impl FnMut(&str, usize, &str)) -> usize {
    let root = root();
    let mut read = 0;
    for dir in roots {
        for file in sources(dir) {
            let name = relative(&root, &file);
            let text = product_text(&fs::read_to_string(&file).expect("a source"));
            read += 1;
            for (at, line) in text.lines().enumerate() {
                each(&name, at + 1, line);
            }
        }
    }
    read
}

/// The text with each inline `#[cfg(test)] mod` block and each comment line blanked, so every
/// line keeps its number.
fn product_text(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let mut kept: Vec<&str> = Vec::with_capacity(lines.len());
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at].trim();
        if line == "#[cfg(test)]" {
            // The item it marks, past any further attributes.
            let mut item = at + 1;
            while item < lines.len() && lines[item].trim_start().starts_with("#[") {
                item += 1;
            }
            let marked = lines.get(item).map_or("", |line| line.trim());
            let module = marked.starts_with("mod ")
                || marked.starts_with("pub mod ")
                || marked.starts_with("pub(crate) mod ");
            if module && !marked.ends_with(';') {
                let end = block_end(&lines, item);
                let blanked = end.min(lines.len() - 1) + 1 - at;
                kept.resize(kept.len() + blanked, "");
                at = end + 1;
                continue;
            }
        }
        kept.push(if line.starts_with("//") {
            ""
        } else {
            lines[at]
        });
        at += 1;
    }
    let mut text = kept.join("\n");
    text.push('\n');
    text
}

/// The line on which the block that opens on line `from` or after closes: a brace in a string
/// (plain, byte or raw), a char, a line comment or a block comment (nested) is no brace. A block
/// never closed ends with the text.
fn block_end(lines: &[&str], from: usize) -> usize {
    let text = lines[from..].join("\n");
    let bytes = text.as_bytes();
    let line_at = |at: usize| {
        from + bytes[..at.min(bytes.len())]
            .iter()
            .filter(|c| **c == b'\n')
            .count()
    };
    let mut depth = 0i64;
    let mut opened = false;
    let mut at = 0;
    while at < bytes.len() {
        let rest = &bytes[at..];
        let after_word = at > 0 && word(bytes[at - 1]);
        if rest.starts_with(b"//") {
            at += rest.iter().position(|c| *c == b'\n').unwrap_or(rest.len());
        } else if rest.starts_with(b"/*") {
            let mut nested = 0;
            while at < bytes.len() {
                if bytes[at..].starts_with(b"/*") {
                    nested += 1;
                    at += 2;
                } else if bytes[at..].starts_with(b"*/") {
                    nested -= 1;
                    at += 2;
                    if nested == 0 {
                        break;
                    }
                } else {
                    at += 1;
                }
            }
        } else if let Some(end) = (!after_word).then(|| string_end(bytes, at)).flatten() {
            at = end;
        } else if rest[0] == b'\'' {
            at = char_end(&text, at);
        } else {
            match rest[0] {
                b'{' => {
                    depth += 1;
                    opened = true;
                }
                b'}' => {
                    depth -= 1;
                    if opened && depth <= 0 {
                        return line_at(at);
                    }
                }
                _ => {}
            }
            at += 1;
        }
    }
    lines.len() - 1
}

/// Where the string literal that starts at `at` ends (just past its closing quote): a plain
/// `"…"`, a byte `b"…"`, a raw `r#"…"#` or a raw byte `br#"…"#`; none where no string starts.
fn string_end(bytes: &[u8], at: usize) -> Option<usize> {
    let mut quote = at;
    if bytes.get(quote) == Some(&b'b') {
        quote += 1;
    }
    let raw = bytes.get(quote) == Some(&b'r');
    if raw {
        quote += 1;
    }
    let hashes = if raw {
        bytes[quote..].iter().take_while(|c| **c == b'#').count()
    } else {
        0
    };
    quote += hashes;
    if bytes.get(quote) != Some(&b'"') {
        return None;
    }
    let mut end = quote + 1;
    if raw {
        let close: Vec<u8> = std::iter::once(b'"')
            .chain(std::iter::repeat_n(b'#', hashes))
            .collect();
        while end < bytes.len() && !bytes[end..].starts_with(&close) {
            end += 1;
        }
        return Some((end + close.len()).min(bytes.len()));
    }
    while end < bytes.len() && bytes[end] != b'"' {
        end += if bytes[end] == b'\\' { 2 } else { 1 };
    }
    Some((end + 1).min(bytes.len()))
}

/// Past the char literal that starts at `at` (`'x'`, `'\''`, `'\u{7d}'`), or past the quote
/// alone where it is a lifetime's (`'a`).
fn char_end(text: &str, at: usize) -> usize {
    let bytes = text.as_bytes();
    if bytes.get(at + 1) == Some(&b'\\') {
        return bytes[at + 3..]
            .iter()
            .position(|c| *c == b'\'')
            .map_or(bytes.len(), |n| at + 3 + n + 1);
    }
    match text[at + 1..].chars().next() {
        Some(c) if bytes.get(at + 1 + c.len_utf8()) == Some(&b'\'') => at + 2 + c.len_utf8(),
        _ => at + 1,
    }
}

/// The product's sources under a folder: not tests or their support.
fn sources(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    walk(dir, &mut found);
    found.sort();
    found
}

fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if !matches!(
                name.as_str(),
                "tests" | "testing" | "target" | "node_modules"
            ) {
                walk(&path, found);
            }
        } else if name.ends_with(".rs") && name != "tests.rs" && name != "testing.rs" {
            found.push(path);
        }
    }
}

/// The statement's words, upper-cased, with quotes and brackets taken as spaces.
fn words(statement: &str) -> Vec<String> {
    statement
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_uppercase)
        .collect()
}

/// Each table the statement writes, lower-cased, in the order it writes them: a batch of
/// statements in one string writes each; none where it writes none.
fn written(words: &[String]) -> Vec<String> {
    let word = |at: usize| words.get(at).map_or("", String::as_str);
    (0..words.len())
        .filter_map(|at| {
            let table = match word(at) {
                "INSERT" | "REPLACE" if word(at + 1) == "INTO" => at + 2,
                "INSERT" if word(at + 1) == "OR" && word(at + 3) == "INTO" => at + 4,
                "UPDATE" if word(at + 1) == "OR" => at + 3,
                // A trigger's or an upsert's `UPDATE` names no table before its `SET`.
                "UPDATE" if word(at + 2) == "SET" => at + 1,
                "DELETE" if word(at + 1) == "FROM" => at + 2,
                _ => return None,
            };
            words.get(table).map(|table| table.to_ascii_lowercase())
        })
        .collect()
}

/// Whether the statement takes a row away to write one.
fn replacing(words: &[String]) -> bool {
    words.windows(2).any(|pair| {
        (pair[0] == "OR" && pair[1] == "REPLACE") || (pair[0] == "REPLACE" && pair[1] == "INTO")
    })
}

/// Every string of the source with the line it begins on, its words in single spaces. A
/// comment's quotes are no string.
fn strings(text: &str) -> Vec<(usize, String)> {
    let bytes = text.as_bytes();
    let line_of = |at: usize| bytes[..at].iter().filter(|c| **c == b'\n').count() + 1;
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let rest = &bytes[at..];
        if rest.starts_with(b"//") {
            at += rest.iter().position(|c| *c == b'\n').unwrap_or(rest.len());
        } else if rest.starts_with(b"/*") {
            at += text[at..].find("*/").map_or(rest.len(), |n| n + 2);
        } else if rest.starts_with(b"'\"'") {
            at += 3;
        } else if (rest.starts_with(b"r\"") || rest.starts_with(b"r#"))
            && (at == 0 || !word(bytes[at - 1]))
        {
            let hashes = rest[1..].iter().take_while(|c| **c == b'#').count();
            if rest.get(1 + hashes) != Some(&b'"') {
                at += 1;
                continue;
            }
            let start = at + 2 + hashes;
            let close = format!("\"{}", "#".repeat(hashes));
            let end = text[start..]
                .find(&close)
                .map_or(bytes.len(), |n| start + n);
            found.push((line_of(at), spaced(&text[start..end])));
            at = end + close.len();
        } else if rest[0] == b'"' {
            let mut end = at + 1;
            while end < bytes.len() && bytes[end] != b'"' {
                end += if bytes[end] == b'\\' { 2 } else { 1 };
            }
            let end = end.min(bytes.len());
            // A line's end escaped by a backslash joins the lines.
            found.push((
                line_of(at),
                spaced(&text[at + 1..end].replace("\\\n", " ").replace("\\n", " ")),
            ));
            at = end + 1;
        } else {
            at += 1;
        }
    }
    found
}

fn word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn spaced(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
