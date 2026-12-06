//! The source test of the seat: no place of the product compares a participant's role with
//! the chief's (or a lead's) word. A place asks `Seat`'s questions (`cf_proto::seat`): is it
//! the chief, does it coordinate, is it a member, does it give tasks.
//!
//! It does not look for shapes of comparison; it counts words. Every `"chief"` and `"lead"`
//! literal of the product (Rust, SQL and the page's JavaScript, in double, single, back-tick
//! and escaped quotes; comments, test items, test support, the end-to-end crate, frozen
//! migrations and `Seat` itself left out) is a place, named by its file and its line's text.
//! `ALLOWED` holds each place that compares no role (an address, a lookup by the reserved
//! handle, a word a message says) and each that a later step of the leads build owns, with
//! its reason. A place not in the list fails, so does a new one beside an allowed one in the
//! same file (its line's text is not the allowed one), and so does an entry whose place is gone.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use regex::Regex;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// File (from the repository's root), the line's text (its words in single spaces), how many
/// times that line is found in the file, and why it stays. "step 5" and "step 10" are the
/// steps of the leads build that convert them (the leads contracts' section 6).
const ALLOWED: &[(&str, &str, usize, &str)] = &[
    ("crates/cf-daemon/src/api/routes/notes.rs", ".map_or(\"chief\", |thread| thread.task.requester.as_str())", 1, "address: the chief as a note or question's recipient"),
    ("crates/cf-daemon/src/api/routes/tasks.rs", "let lead = match body.get(\"lead\") {", 1, "request: the field --lead names a lead in, no role"),
    ("crates/cf-daemon/src/page/projects.rs", "\"chief\".to_owned(),", 1, "creation: the request's key for the chief's pick"),
    ("crates/cf/src/board/task.rs", "body.insert(\"lead\".into(), lead.into());", 1, "request: the field --lead names a lead in, no role"),
    ("crates/cf-daemon/src/api/routes/staff.rs", "answer[\"chief\"] = coordinator(chief, caller.project.own_hands);", 1, "answer: cf staff's field for the chief, found by its seat"),
    ("crates/cf-daemon/src/api/routes/whoami.rs", "participant[\"lead\"] = json!({ \"scope\": lead.scope, \"ownHands\": lead.own_hands });", 1, "answer: whoami's field for a lead's scope and switch, no role"),
    ("crates/cf/src/board/mod.rs", ".get(\"chief\")", 1, "answer: cf staff's field for the chief"),
    ("crates/cf/src/board/mod.rs", "if let Some(lead) = participant.and_then(|it| it.get(\"lead\")) {", 1, "answer: whoami's field for a lead, no role"),
    ("crates/cf/src/board/mod.rs", "said[\"chief\"] = chief;", 1, "answer: cf staff's JSON field for the chief"),
    ("crates/cf/src/board/mod.rs", "let chiefless = !leads.is_empty() && answer.value().get(\"chief\").is_none_or(Value::is_null);", 1, "answer: whether cf staff's field for the chief is there"),
    ("crates/cf-engine/src/arrival.rs", "None => \"chief\".to_owned(),", 1, "address: the chief as an unproven arrival's recipient where no coordinator window was it"),
    ("crates/cf-engine/src/arrival.rs", ".unwrap_or_else(|| \"chief\".to_owned());", 1, "agy's held-receipt notice: the requester else the chief"),
    ("crates/cf-engine/src/chief_switch.rs", "to: \"chief\".to_owned(),", 2, "address: the chief as a note or question's recipient"),
    ("crates/cf-engine/src/roles/chief.rs", "marked_part(LEAD, \"lead\", slot)", 1, "argument: the marker's role word handed to a text helper"),
    ("crates/cf-engine/src/roles/news.rs", "with_staff_rules(String::new(), \"chief\", Some(now))", 1, "argument: the role word handed to a text helper"),
    ("crates/cf-engine/src/roles.rs", "Ok(with_staff_rules(guide + &specs, \"chief\", rules))", 1, "argument: the role word handed to a text helper"),
    ("crates/cf-engine/src/roles.rs", "\"chief\",", 1, "argument: the role word handed to a text helper"),
    ("crates/cf-engine/src/untaken.rs", ".unwrap_or_else(|| \"chief\".to_owned());", 1, "the untaken notice's address: the requester else the chief"),
    ("crates/cf-ledger/src/conversations/chief.rs", "let chief = store.participant_by_handle(project_id, \"chief\")?;", 4, "lookup: the chief by its reserved handle"),
    ("crates/cf-ledger/src/handles.rs", "WHERE member_id IS NULL AND role NOT IN ('human', 'chief') AND agent IS NOT NULL", 1, "frozen: a migration's helper"),
    ("crates/cf-ledger/src/handles.rs", "\"SELECT id, project_id, handle, harness, model, effort, model_name, role = 'chief'", 1, "frozen: a migration's helper"),
    ("crates/cf-ledger/src/holding.rs", "if recipient.role == \"chief\" && recipient.left_at.is_some() {", 1, "step 10: the heir"),
    ("crates/cf-ledger/src/holding.rs", "\"SELECT id FROM participant WHERE project_id = ? AND role = 'chief' AND left_at IS NULL ORDER BY id DESC LIMIT 1\",", 1, "step 10: the heir"),
    ("crates/cf-ledger/src/leads.rs", "\"SELECT COUNT(*) FROM participant WHERE project_id = ? AND role = 'lead' AND left_at IS NULL\",", 1, "own: the lead's module counts the leads present against the limit"),
    ("crates/cf-ledger/src/leads.rs", "role: Some(\"lead\"),", 1, "own: the lead's module makes the role"),
    ("crates/cf-ledger/src/leads.rs", "WHERE p.id = ? AND p.project_id = ? AND p.role = 'lead'\",", 1, "own: the lead's module finds a lead of the project to change or reopen"),
    ("crates/cf-daemon/src/page/leads.rs", ".reopen_lead(body.whole(\"project\")?, body.whole(\"lead\")?)", 1, "request: the field a lead is named in, no role"),
    ("crates/cf-daemon/src/page/leads.rs", "let lead = body.whole(\"lead\")?;", 1, "request: the field a lead is named in, no role"),
    ("crates/cf-daemon/src/page/leads.rs", "one(\"lead\", changed)", 1, "answer: the key a lead is answered under, no role"),
    ("crates/cf-daemon/src/page/leads.rs", "one(\"lead\", page.engine.add_lead(project, lead).await?)", 1, "answer: the key a lead is answered under, no role"),
    ("crates/cf-ledger/src/messages/mail.rs", "if handle == \"chief\" {", 1, "address: the chief by its reserved handle, read only for a lead"),
    ("crates/cf-ledger/src/messages/mail.rs", "\"SELECT id FROM participant WHERE project_id = ? AND handle = ? AND role = 'lead'\",", 1, "lookup: a named lead of the project, present or removed"),
    ("crates/cf-ledger/src/messages/mail.rs", "\"SELECT id FROM participant WHERE project_id = ? AND role = 'chief'", 1, "lookup: the project's present chief, the address of a lead's mail"),
    ("crates/cf-ledger/src/messages/mail.rs", "AND m.urgent = 0 AND p.role NOT IN ('chief', 'lead', 'human')", 2, "own: the questions of fact a member's window holds, in SQL"),
    ("crates/cf-ledger/src/messages/mail.rs", "\"SELECT EXISTS (SELECT 1 FROM participant WHERE project_id = ? AND role = 'lead')\",", 1, "lookup: whether the project ever had a lead, one that left included"),
    ("crates/cf-ledger/src/meeting.rs", "WHERE seat.id = {alias}.recipient_id AND seat.role = 'chief')", 1, "own: the chief's meeting and wake-up, in SQL"),
    ("crates/cf-ledger/src/model.rs", "pub const COORDINATOR_HANDLES: [&str; 2] = [\"human\", \"chief\"];", 1, "names: the reserved handles"),
    ("crates/cf-ledger/src/projects.rs", "let chief = value.get(\"chief\");", 1, "creation: the chief made, or the request's key"),
    ("crates/cf-ledger/src/projects.rs", "NewParticipant::coordinator(\"chief\", Some(chief_harness)),", 1, "creation: the chief made, or the request's key"),
    ("crates/cf-ledger/src/wake_ups/due.rs", "WHERE c.id = t.assignee_id AND c.role = 'chief')", 1, "own: the chief's meeting and wake-up, in SQL"),
    ("crates/cf-ledger/src/wake_ups/due.rs", "AND json_extract(data, '$.from') IS NOT 'chief'))\",", 1, "words: what a message or an event says"),
    ("crates/cf-ledger/src/wake_ups/due.rs", "let chief = store.participant_by_handle(project_id, \"chief\")?;", 2, "lookup: the chief by its reserved handle"),
    ("crates/cf-ledger/src/wake_ups/due.rs", "to: \"chief\",", 1, "address: the chief as a note or question's recipient"),
    ("crates/cf-ledger/src/wake_ups/waiting.rs", "WHERE m.project_id = ?1 AND sender.role = 'chief' AND reader.role = 'human'", 1, "own: the chief's meeting and wake-up, in SQL"),
    ("crates/cf-ledger/src/wake_ups/waiting.rs", "let chief = store.participant_by_handle(project_id, \"chief\")?;", 1, "lookup: the chief by its reserved handle"),
    ("crates/cf-ledger/src/wake_ups/waiting.rs", "AND kind = 'message.sent' AND json_extract(data, '$.from') = 'chief'", 1, "words: what a message or an event says"),
    ("crates/cf-ledger/src/wake_ups/waiting.rs", "AND ((kind = 'message.sent' AND json_extract(data, '$.from') = 'chief'", 1, "words: what a message or an event says"),
    ("crates/cf-ledger/src/wake_ups/waiting.rs", "AND json_extract(data, '$.from') = 'chief')", 1, "words: what a message or an event says"),
    ("crates/cf-ledger/src/wake_ups/waiting.rs", "OR (kind = 'task.state' AND json_extract(data, '$.by') = 'chief')))\",", 1, "words: what a message or an event says"),
    ("app/ui/core/app.js", "focus: 'chief',", 1, "page: a handle or a label, no role"),
    ("app/ui/core/app.js", "state.focus = 'chief'", 4, "page: a handle or a label, no role"),
    ("app/ui/core/app.js", "if (!lanes.some((lane) => lane.participant.handle === state.focus)) state.focus = 'chief'", 1, "page: a handle or a label, no role"),
    ("app/ui/core/board.js", "element('span', 'strip-number', lead ? leadName(participant).toLowerCase() : 'chief'),", 1, "page: a handle or a label, no role"),
    ("app/ui/core/dialogs.js", "{ fields = 'chief', who = { a: 'the chief', its: \"the chief's\" }, switchHelp = true } = {},", 1, "page: the prefix of a form's field names (chiefHarness), no role"),
    ("app/ui/core/lead-dialog.js", "fields: 'lead',", 1, "page: the prefix of a form's field names (leadHarness), no role"),
    ("app/ui/core/leads.js", "export const CHIEF_HUE = 'chief'", 1, "page: the chief's colour, a token of the page's styles, no role"),
];

/// The folders and files the scan skips by name's convention (`tests`, `migrations`, `target`,
/// `cf-e2e`, `node_modules`, `tests.rs`, `*_tests.rs`, `selftest.js`) and, listed exactly as
/// they are today, those whose names a product folder could take later: a new folder or file
/// of these names is read until it is listed here.
const SKIPPED: &[&str] = &[
    "app/src-tauri/src/testing",
    "app/src-tauri/src/testing.rs",
    "app/ui/vendor",
    "crates/cf-daemon/src/contract",
    "crates/cf-daemon/src/screens/testing.rs",
    "crates/cf-daemon/src/testing.rs",
    "crates/cf-engine/src/testing",
    "crates/cf-harness/src/contract",
    "crates/cf-harness/src/shared/specmint/testing.rs",
    "crates/cf-harness/src/testing",
    "crates/cf-ledger/src/testing",
    "crates/cf-ledger/src/testing.rs",
    "crates/cf-panes/src/process_tree/testing.rs",
    "crates/cf-panes/src/testing.rs",
    "crates/cf-process/src/testing.rs",
    "tools/cf-publish/src/testing",
    "tools/xtask/src/sidecar/testing.rs",
    "tools/xtask/src/updater_smoke/testing.rs",
    "tools/xtask/src/windows/testing.rs",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The product's sources: not tests, test support, the end-to-end crate or migrations.
fn sources(root: &Path, dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let relative = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        // Asked of the path with one separator: Windows spells it `app\ui`.
        let in_the_page = relative.contains("app/ui");
        if SKIPPED.contains(&relative.as_str()) {
            continue;
        }
        if path.is_dir() {
            let skipped = matches!(
                name.as_str(),
                "tests" | "migrations" | "target" | "cf-e2e" | "node_modules"
            );
            if !skipped {
                sources(root, &path, found);
            }
        } else if (name.ends_with(".rs")
            && name != "tests.rs"
            && !name.ends_with("_tests.rs")
            && !path.ends_with("cf-proto/src/seat.rs"))
            || (name.ends_with(".js")
                && in_the_page
                && !name.ends_with("selftest.js")
                && name != "seat.js")
        {
            found.push(path);
        }
    }
}

/// The file's lines without its test-only items: a `#[cfg(test)]` at the margin and the item
/// after it, to its closing brace at the margin or its semicolon.
fn without_tests(text: &str) -> Vec<&str> {
    let mut kept = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if line.trim_end() != "#[cfg(test)]" {
            kept.push(line);
            continue;
        }
        let mut item = lines.next().unwrap_or_default();
        while item.starts_with("#[") {
            item = lines.next().unwrap_or_default();
        }
        if !item.ends_with(';') {
            for rest in lines.by_ref() {
                if rest == "}" {
                    break;
                }
            }
        }
    }
    kept
}

/// Whether a line (its words in single spaces) is a comment. A leading `*` is a comment's
/// continuation in the page's JS files; in Rust it is one only as `* ` or `*/`, for a line that
/// begins with a dereference (`*role == "chief"`) is code.
fn is_comment(in_js: bool, words: &str) -> bool {
    words.starts_with("//")
        || words.starts_with("/*")
        || if in_js {
            words.starts_with('*')
        } else {
            words == "*" || words.starts_with("* ") || words.starts_with("*/")
        }
}

/// Every place: (file, the line's words) and how many times the file holds that line with a
/// literal, counting each literal.
fn places() -> BTreeMap<(String, String), usize> {
    let literal = Regex::new(r#"[\\"'`](?:chief|lead)[\\"'`]"#).unwrap();
    let root = root().canonicalize().unwrap();
    let mut files = Vec::new();
    for dir in ["crates", "app/src-tauri/src", "tools", "app/ui"] {
        sources(&root, &root.join(dir), &mut files);
    }
    let mut found = BTreeMap::new();
    for file in files {
        let relative = file
            .canonicalize()
            .unwrap()
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let text = fs::read_to_string(&file).unwrap();
        for line in without_tests(&text) {
            let words = line.split_whitespace().collect::<Vec<_>>().join(" ");
            if is_comment(relative.ends_with(".js"), &words) {
                continue;
            }
            let count = literal.find_iter(line).count();
            if count > 0 {
                *found.entry((relative.clone(), words)).or_insert(0) += count;
            }
        }
    }
    found
}

#[test]
fn every_chief_and_lead_word_of_the_product_is_a_place_that_compares_nothing_or_is_owned_by_a_step()
{
    let found = places();
    let mut told = Vec::new();
    for ((file, words), count) in &found {
        let allowed = ALLOWED
            .iter()
            .find(|(name, line, _, _)| name == file && line == words)
            .map_or(0, |(_, _, count, _)| *count);
        if *count != allowed {
            told.push(format!("{file}: {count} of `{words}`, {allowed} allowed"));
        }
    }
    for (file, words, count, _) in ALLOWED {
        if !found.contains_key(&((*file).to_owned(), (*words).to_owned())) {
            told.push(format!(
                "{file}: `{words}` is gone, {count} allowed: take its entry out"
            ));
        }
    }
    assert!(
        told.is_empty(),
        "ask a question of `cf_proto::seat::Seat` (is_chief, coordinates, is_member, \
         gives_tasks) instead of comparing a role with a word; a word that compares nothing \
         goes in ALLOWED with its reason:\n{}",
        told.join("\n")
    );
}

#[test]
fn what_is_allowed_is_counted_by_place() {
    let total: usize = ALLOWED.iter().map(|(_, _, count, _)| count).sum();
    assert_eq!(total, places().values().sum::<usize>());
}

#[test]
fn a_rust_line_that_begins_with_a_dereference_is_not_a_comment() {
    assert!(!is_comment(false, "*role == \"chief\" {"));
    assert!(!is_comment(false, "*role"));
    assert!(is_comment(false, "* a comment's continuation"));
    assert!(is_comment(false, "*/"));
    assert!(is_comment(false, "//"));
    assert!(is_comment(false, "/* a block */"));
    assert!(is_comment(true, "* a comment's continuation"));
    assert!(is_comment(true, "*/"));
}

#[test]
fn every_skipped_path_is_there() {
    let gone: Vec<_> = SKIPPED
        .iter()
        .filter(|path| !root().join(path).exists())
        .collect();
    assert!(gone.is_empty(), "take out of SKIPPED: {gone:?}");
}
