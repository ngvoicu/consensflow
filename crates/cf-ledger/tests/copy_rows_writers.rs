//! A source test: the rows of a copy, a feature, a landing and a check are written by the
//! ledger's named operations and by nothing else of the product. The tables hold part of
//! their rules; the rest holds where the rows are written (a path added to a copy's history,
//! never an `id` moved), so a statement past these places is a hole in them. Raw SQL past
//! the ledger's operations can still break the rows: this holds that the product has none.
//!
//! Read from the text: every string of every product source that inserts into, updates,
//! replaces into or deletes from one of the four tables is a place, named by its file, the
//! function it is in and the statement. `ALLOWED` holds each. In the ledger no statement
//! says `OR REPLACE` or `REPLACE INTO` at all.

#![allow(clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};

const TABLES: [&str; 7] = [
    "copy",
    "feature",
    "feature_landing",
    "feature_check",
    "feature_check_delivery",
    "landing_attempt",
    "landing_proposal",
];

/// File (from the repository's root), function, statement with its words in single spaces.
const ALLOWED: [(&str, &str, &str); 26] = [
    (
        "crates/cf-ledger/src/copies.rs",
        "copy_made",
        "UPDATE copy SET made_at = ?, carried = ?, carried_ever = ?, removed_at = NULL WHERE id = ?",
    ),
    (
        "crates/cf-ledger/src/copies.rs",
        "copy_named",
        "UPDATE copy SET folder = ?, branch = ?, base = ?, named_at = ? WHERE id = ?",
    ),
    (
        "crates/cf-ledger/src/copies.rs",
        "session_copy",
        "INSERT INTO copy (project_id, task_number, from_copy_id, into_copy_id, start_from, created_at) VALUES (?, ?, ?, ?, ?, ?)",
    ),
    // Step 19: the accept's mark, set by one write and cleared by its every end.
    (
        "crates/cf-ledger/src/copies/accept.rs",
        "begin_accept",
        "UPDATE copy SET busy = 'accept', busy_task = ?, busy_result = ?, busy_by = ?, busy_since = ? WHERE id = ?",
    ),
    (
        "crates/cf-ledger/src/copies/accept.rs",
        "clear",
        "UPDATE copy SET busy = NULL, busy_task = NULL, busy_result = NULL, busy_by = NULL, busy_since = NULL WHERE id = ? AND busy = 'accept'",
    ),
    // Step 20: the landing's mark, its row written once, and the owner's look.
    (
        "crates/cf-ledger/src/copies/land.rs",
        "approve_landing",
        "INSERT INTO landing_attempt (copy_id, message_id, owner, head, target, branch) VALUES (?, ?, ?, ?, ?, ?)",
    ),
    (
        "crates/cf-ledger/src/copies/land.rs",
        "approve_landing",
        "UPDATE copy SET busy = 'land', busy_task = ?, busy_result = NULL, busy_by = ?, busy_since = ? WHERE id = ?",
    ),
    (
        "crates/cf-ledger/src/copies/land.rs",
        "begin_landing",
        "INSERT INTO landing_attempt (copy_id, owner, head, target, branch) VALUES (?, ?, ?, ?, ?)",
    ),
    (
        "crates/cf-ledger/src/copies/land.rs",
        "begin_landing",
        "INSERT INTO landing_proposal (message_id, owner, head, target, branch) VALUES (?, ?, ?, ?, ?)",
    ),
    (
        "crates/cf-ledger/src/copies/land.rs",
        "begin_landing",
        "UPDATE copy SET busy = 'land', busy_task = ?, busy_result = NULL, busy_by = ?, busy_since = ? WHERE id = ?",
    ),
    (
        "crates/cf-ledger/src/copies/land.rs",
        "clear",
        "UPDATE copy SET busy = NULL, busy_task = NULL, busy_result = NULL, busy_by = NULL, busy_since = NULL WHERE id = ? AND busy = 'land'",
    ),
    (
        "crates/cf-ledger/src/copies/land.rs",
        "end_landing",
        "DELETE FROM landing_attempt WHERE copy_id = ?",
    ),
    (
        "crates/cf-ledger/src/copies/land.rs",
        "landed",
        "DELETE FROM landing_attempt WHERE id = ?",
    ),
    (
        "crates/cf-ledger/src/copies/land.rs",
        "landed",
        "INSERT INTO feature_landing (feature_id, head, branch, target_was, by_id, at) VALUES (?, ?, ?, ?, ?, ?)",
    ),
    (
        "crates/cf-ledger/src/copies/land.rs",
        "landed",
        "UPDATE feature SET looked_head = NULL, looked_target = NULL, looked_branch = NULL, looked_at = NULL WHERE task_id = ?",
    ),
    (
        "crates/cf-ledger/src/copies/land.rs",
        "looked",
        "UPDATE feature SET looked_head = ?, looked_target = ?, looked_branch = ?, looked_at = ? WHERE task_id = ?",
    ),
    // Step 24a: the person's Remove, its mark set by one write and cleared by its every end,
    // the row marked removed, and a cancelled copy's build folders marked and freed once.
    (
        "crates/cf-ledger/src/copies/remove.rs",
        "begin_remove",
        "UPDATE copy SET busy = 'remove', busy_task = ?, busy_result = NULL, busy_by = ?, busy_since = ? WHERE id = ?",
    ),
    (
        "crates/cf-ledger/src/copies/remove.rs",
        "build_freed",
        "UPDATE copy SET free_build = 0 WHERE id = ?",
    ),
    (
        "crates/cf-ledger/src/copies/remove.rs",
        "clear",
        "UPDATE copy SET busy = NULL, busy_task = NULL, busy_result = NULL, busy_by = NULL, busy_since = NULL WHERE id = ? AND busy = 'remove'",
    ),
    (
        "crates/cf-ledger/src/copies/remove.rs",
        "mark_build_to_free",
        "UPDATE copy SET free_build = 1 WHERE id = ? AND made_at IS NOT NULL AND removed_at IS NULL",
    ),
    (
        "crates/cf-ledger/src/copies/remove.rs",
        "removed",
        "UPDATE copy SET removed_at = ?, free_build = 0, busy = NULL, busy_task = NULL, busy_result = NULL, busy_by = NULL, busy_since = NULL WHERE id = ? AND busy = 'remove'",
    ),
    (
        "crates/cf-ledger/src/features.rs",
        "check_feature",
        "INSERT INTO feature_check (feature_id, head, result, by_id, evidence_task_id, words, recorded_by_id, at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    ),
    (
        "crates/cf-ledger/src/features.rs",
        "link_check_message",
        "INSERT INTO feature_check_delivery (check_id, message_id) VALUES (?, ?)",
    ),
    (
        "crates/cf-ledger/src/features.rs",
        "write_row",
        "INSERT INTO copy (project_id, task_number, created_at) VALUES (?, ?, ?)",
    ),
    (
        "crates/cf-ledger/src/features.rs",
        "write_row",
        "INSERT INTO feature (task_id, copy_id, no_copy_because) VALUES (?, ?, ?)",
    ),
    // A removal hands a feature on with its look cleared: its inheritor looks itself (leads
    // step 10b).
    (
        "crates/cf-ledger/src/removal.rs",
        "move_task",
        "UPDATE feature SET looked_head = NULL, looked_target = NULL, looked_branch = NULL, looked_at = NULL WHERE task_id = ?",
    ),
];

#[test]
fn only_the_ledgers_named_operations_write_a_copys_and_a_features_rows() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for dir in ["crates", "app/src-tauri/src", "tools"] {
        sources(&root.join(dir), &mut files);
    }
    let mut writes = Vec::new();
    let mut replaces = Vec::new();
    let mut read = 0;
    for file in files {
        let name = file
            .strip_prefix(&root)
            .expect("under the root")
            .to_string_lossy()
            .replace('\\', "/");
        let text = fs::read_to_string(&file).expect("a source");
        let text = text
            .split("#[cfg(test)]\nmod tests")
            .next()
            .expect("the code before its tests");
        read += 1;
        for (function, statement) in strings(text) {
            let words = words(&statement);
            if name.starts_with("crates/cf-ledger/") && replacing(&words) {
                replaces.push(format!("{name}: {function}: {statement}"));
            }
            if written(&words).is_some_and(|table| TABLES.contains(&table.as_str())) {
                writes.push((name.clone(), function, statement));
            }
        }
    }
    assert!(read > 300, "the sources were read: {read}");
    writes.sort();
    let allowed: Vec<(String, String, String)> = ALLOWED
        .iter()
        .map(|(file, function, statement)| {
            ((*file).into(), (*function).into(), (*statement).into())
        })
        .collect();
    assert_eq!(
        writes, allowed,
        "a copy's, a feature's, a landing's and a check's rows are written by the ledger's \
         named operations alone"
    );
    assert_eq!(replaces, Vec::<String>::new(), "a replace takes a row away");
}

#[test]
fn a_statement_is_told_by_its_words_however_it_is_laid_out() {
    for (statement, table) in [
        ("INSERT INTO copy (id) VALUES (1)", Some("copy")),
        (
            "insert or replace into feature_check (id) values (1)",
            Some("feature_check"),
        ),
        (
            "REPLACE INTO feature_landing VALUES (1)",
            Some("feature_landing"),
        ),
        ("UPDATE OR REPLACE copy\n   SET id = ?", Some("copy")),
        ("UPDATE\n\"feature\" SET copy_id = 1", Some("feature")),
        ("DELETE FROM copy WHERE id = ?", Some("copy")),
        (
            "WITH x AS (SELECT 1) UPDATE copy SET busy = NULL",
            Some("copy"),
        ),
        ("UPDATE project SET copies = 1", Some("project")),
        ("SELECT * FROM copy", None),
        ("a copy is written once", None),
    ] {
        assert_eq!(written(&words(statement)).as_deref(), table, "{statement}");
    }
    assert!(replacing(&words("INSERT OR REPLACE INTO t VALUES (1)")));
    assert!(replacing(&words("replace into t values (1)")));
    assert!(replacing(&words("UPDATE OR REPLACE t SET a = 1")));
    assert!(!replacing(&words("SELECT replace(name, 'a', 'b') FROM t")));
}

/// The statement's words, upper-cased, with quotes and brackets taken as spaces.
fn words(statement: &str) -> Vec<String> {
    statement
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_uppercase)
        .collect()
}

/// The table the statement writes, lower-cased; none where it writes none.
fn written(words: &[String]) -> Option<String> {
    let word = |at: usize| words.get(at).map_or("", String::as_str);
    (0..words.len()).find_map(|at| {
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
}

/// Whether the statement takes a row away to write one.
fn replacing(words: &[String]) -> bool {
    words.windows(2).any(|pair| {
        (pair[0] == "OR" && pair[1] == "REPLACE") || (pair[0] == "REPLACE" && pair[1] == "INTO")
    })
}

/// Every string of the source with the function it is in, its words in single spaces. A
/// comment's quotes are no string.
fn strings(text: &str) -> Vec<(String, String)> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut function = String::new();
    let mut at = 0;
    while at < bytes.len() {
        let rest = &bytes[at..];
        if rest.starts_with(b"//") {
            at += rest.iter().position(|c| *c == b'\n').unwrap_or(rest.len());
        } else if rest.starts_with(b"/*") {
            at += text[at..].find("*/").map_or(rest.len(), |n| n + 2);
        } else if rest.starts_with(b"fn ") && (at == 0 || !word(bytes[at - 1])) {
            let name: Vec<u8> = rest[3..].iter().copied().take_while(|c| word(*c)).collect();
            function = String::from_utf8_lossy(&name).into_owned();
            at += 3;
        } else if rest.starts_with(b"'\"'") {
            at += 3;
        } else if rest.starts_with(b"r\"") || rest.starts_with(b"r#") {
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
            found.push((function.clone(), spaced(&text[start..end])));
            at = end + close.len();
        } else if rest[0] == b'"' {
            let mut end = at + 1;
            while end < bytes.len() && bytes[end] != b'"' {
                end += if bytes[end] == b'\\' { 2 } else { 1 };
            }
            let end = end.min(bytes.len());
            // A line's end escaped by a backslash joins the lines.
            found.push((
                function.clone(),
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

/// The product's sources: not tests, test support, the end-to-end crate or migrations.
fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if !matches!(
                name.as_str(),
                "tests" | "testing" | "migrations" | "target" | "cf-e2e" | "node_modules"
            ) {
                sources(&path, found);
            }
        } else if name.ends_with(".rs")
            && name != "tests.rs"
            && name != "testing.rs"
            && !name.ends_with("_tests.rs")
        {
            found.push(path);
        }
    }
}
