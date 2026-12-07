//! A source test (leads step 10a, the review bar's blocker 2): the rows of a removal's handover
//! (`handover`) and of the questions that changed hands with it (`inherited`) are written by the
//! functions of `handover.rs` that the removal's one write runs, and by nothing else of the
//! product. The two tables are kept as they happened (their triggers refuse a change but a
//! deleted note's, and a delete but their participants'); who answers, who is reminded and who
//! may read is read from them, so a statement past these places is a hole in every one of those.
//!
//! Read from the text as `copy_rows_writers.rs` reads it: every string of every product source
//! that inserts into, updates, replaces into or deletes from one of the two tables is a place,
//! named by its file, the function it is in and the statement. `ALLOWED` holds each.

#![allow(clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};

const TABLES: [&str; 2] = ["handover", "inherited"];

/// File (from the repository's root), function, statement with its words in single spaces.
const ALLOWED: [(&str, &str, &str); 4] = [
    (
        "crates/cf-ledger/src/handover.rs",
        "add_hop",
        "INSERT INTO inherited (question_id, hop, left_id, to_id) VALUES (?1, ?2, ?3, ?4)",
    ),
    (
        "crates/cf-ledger/src/handover.rs",
        "link_summary",
        "UPDATE handover SET note_id = ?3 WHERE left_id = ?1 AND to_id = ?2 AND note_id IS NULL AND EXISTS (SELECT 1 FROM message n WHERE n.id = ?3 AND n.recipient_id = ?2 AND n.kind = 'note')",
    ),
    (
        "crates/cf-ledger/src/handover.rs",
        "open",
        "INSERT INTO handover (left_id, to_id, rest, after_id) VALUES (?1, ?2, ?3, ?4)",
    ),
    (
        "crates/cf-ledger/src/handover.rs",
        "summary_received",
        "UPDATE handover SET first_read_at = ?2 WHERE note_id = ?1 AND first_read_at IS NULL",
    ),
];

#[test]
fn only_the_removals_own_write_writes_a_handover_and_an_inherited_question() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for dir in ["crates", "app/src-tauri/src", "tools"] {
        sources(&root.join(dir), &mut files);
    }
    let mut writes = Vec::new();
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
            if written(&words(&statement))
                .iter()
                .any(|table| TABLES.contains(&table.as_str()))
            {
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
        "a handover's and an inherited question's rows are written by the removal's own write alone"
    );
}

/// The statement's words, upper-cased, with quotes and brackets taken as spaces.
fn words(statement: &str) -> Vec<String> {
    statement
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_uppercase)
        .collect()
}

/// Every table the statement writes, lower-cased, each statement of a batch included; none
/// where it writes none.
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

#[test]
fn a_write_after_the_first_statement_of_a_batch_is_a_write() {
    let batch = "UPDATE message SET state = 'cancelled' WHERE id = ?1;
                 INSERT INTO inherited (question_id, hop, left_id, to_id) VALUES (?1, 1, ?2, ?3);
                 DELETE FROM handover WHERE left_id = ?2";
    let found = written(&words(batch));
    assert_eq!(found, ["message", "inherited", "handover"]);
    let (_, statement) = strings(&format!("fn batch() {{ db.execute_batch(\"{batch}\") }}"))
        .into_iter()
        .next()
        .expect("the batch's string");
    assert!(written(&words(&statement))
        .iter()
        .any(|table| TABLES.contains(&table.as_str())));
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
