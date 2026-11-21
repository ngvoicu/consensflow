//! The reader against what agy 1.5.13 wrote on gpt-oss-120b-medium (`tests/fixtures/agy/live`, three
//! short runs of T-1861 in the kit's kept home, scrubbed): a plain answer, a tool call and its
//! answer, and an Escape that cut a turn before the next was asked.

use std::fs;
use std::path::{Path, PathBuf};

use cf_base::env::Env;

use super::*;
use crate::records::{Options, Reading};
use crate::shared::record::reading::{Record, Role, Settlement};

const OK: &str = "00000000-0000-4000-8000-000000000001";
const TOOL: &str = "00000000-0000-4000-8000-000000000002";
const INTERRUPTED: &str = "00000000-0000-4000-8000-000000000003";

fn fixture(name: &str) -> String {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/agy/live")
        .join(name)
        .join("transcript_full.jsonl");
    fs::read_to_string(file).unwrap()
}

/// A home that holds `lines` of the transcript of `session`, as agy keeps it.
fn home_with(session: &str, text: &str) -> (tempfile::TempDir, Env) {
    let home = tempfile::tempdir().unwrap();
    let file = transcript_in(home.path(), session);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, text).unwrap();
    let env = Env::from_vars([("HOME", home.path().to_str().unwrap())]);
    (home, env)
}

fn first(text: &str, lines: usize) -> String {
    text.lines()
        .take(lines)
        .map(|line| format!("{line}\n"))
        .collect()
}

fn read(session: &str, text: &str) -> Reading {
    let (_home, env) = home_with(session, text);
    let mut reader = reader(session, &env);
    (*reader.look(&Options::default(), 0)).clone()
}

fn record(reading: Reading) -> Record {
    match reading {
        Reading::Known(record) => record,
        other => panic!("not read: {other:?}"),
    }
}

fn words(record: &Record) -> Vec<(Role, String)> {
    record
        .items
        .iter()
        .map(|item| (item.role, item.text.to_string()))
        .collect()
}

#[test]
fn the_transcript_is_where_agy_keeps_a_conversations_brain() {
    assert_eq!(
        transcript_in(Path::new("/h"), "c1"),
        PathBuf::from(
            "/h/.gemini/antigravity-cli/brain/c1/.system_generated/logs/transcript_full.jsonl"
        )
    );
}

#[test]
fn a_plain_answer_is_a_settled_turn_of_the_users_words_and_the_models() {
    let record = record(read(OK, &fixture("ok")));
    assert_eq!(
        words(&record),
        [
            (Role::User, "Reply with exactly the word: ok".to_owned()),
            (Role::Assistant, "ok".to_owned())
        ]
    );
    assert_eq!(record.settlement, Settlement::Settled);
    assert!(!record.in_flight && !record.failed && !record.aborted);
}

#[test]
fn a_users_message_with_no_answer_yet_is_a_turn_in_flight() {
    let record = record(read(OK, &first(&fixture("ok"), 1)));
    assert_eq!(record.settlement, Settlement::InFlight);
    assert!(record.in_flight);
}

#[test]
fn a_tool_call_without_its_result_and_a_result_without_the_answer_keep_the_turn_open() {
    let text = fixture("tool");
    for lines in [2, 3] {
        let record = record(read(TOOL, &first(&text, lines)));
        assert!(record.in_flight, "{lines} lines");
        assert_eq!(record.settlement, Settlement::InFlight);
    }
    let call = record(read(TOOL, &first(&text, 2)));
    let last = call
        .last_call
        .expect("the call is the last one the record shows");
    assert_eq!(last.tool, "run_command");
    let done = record(read(TOOL, &text));
    assert_eq!(done.settlement, Settlement::Settled);
    assert_eq!(done.items.last().unwrap().text.as_ref(), "hello_agy");
}

#[test]
fn an_escape_ends_the_turn_aborted_and_the_next_message_answers_on() {
    let text = fixture("interrupted");
    let cut = record(read(INTERRUPTED, &first(&text, 3)));
    assert_eq!(cut.settlement, Settlement::Settled);
    assert!(cut.aborted, "the stream was interrupted");
    assert!(!cut.failed, "an Escape is no failure");
    let after = record(read(INTERRUPTED, &text));
    assert_eq!(after.settlement, Settlement::Settled);
    assert!(!after.aborted);
    assert_eq!(after.items.last().unwrap().text.as_ref(), "after");
}

#[test]
fn any_other_error_step_fails_the_turn_in_agys_own_words() {
    let mut text = first(&fixture("ok"), 1);
    text.push_str(r#"{"step_index":1,"source":"SYSTEM","type":"ERROR_MESSAGE","status":"DONE","error":"model overloaded","content":"Error: model overloaded"}"#);
    text.push('\n');
    let record = record(read(OK, &text));
    assert!(record.failed);
    assert_eq!(record.failure.as_deref(), Some("model overloaded"));
    assert_eq!(record.settlement, Settlement::Settled);
}

#[test]
fn a_conversation_with_no_transcript_yet_is_a_record_not_there() {
    let home = tempfile::tempdir().unwrap();
    let env = Env::from_vars([("HOME", home.path().to_str().unwrap())]);
    let reading = (*reader(OK, &env).look(&Options::default(), 0)).clone();
    assert!(matches!(reading, Reading::Missing(_)), "{reading:?}");
}

#[test]
fn a_hooks_word_of_where_the_transcript_is_beats_the_home_the_daemon_reads() {
    // The conversation's brain is in a home the daemon does not run on (the kit's runs).
    let elsewhere = tempfile::tempdir().unwrap();
    let file = elsewhere.path().join("transcript_full.jsonl");
    fs::write(&file, fixture("ok")).unwrap();
    let config = tempfile::tempdir().unwrap();
    let launch = config
        .path()
        .join("integrations/agy/11111111-1111-4111-8111-111111111111");
    fs::create_dir_all(&launch).unwrap();
    let event = serde_json::json!({
        "event": "SessionStart",
        "payload": {"conversationId": OK, "transcriptPath": file.to_str().unwrap()}
    });
    fs::write(
        launch.join("events.jsonl"),
        format!("{{}}\nnot json\n{event}\n"),
    )
    .unwrap();
    let daemon_home = tempfile::tempdir().unwrap();
    let env = Env::from_vars([
        ("HOME", daemon_home.path().to_str().unwrap()),
        ("CONSENSFLOW_HOME", config.path().to_str().unwrap()),
    ]);
    let reading = (*reader(OK, &env).look(&Options::default(), 0)).clone();
    assert_eq!(record(reading).settlement, Settlement::Settled);
    // Another conversation's events name no file for this one: its home is read, and holds none.
    let other = (*reader(TOOL, &env).look(&Options::default(), 0)).clone();
    assert!(matches!(other, Reading::Missing(_)), "{other:?}");
}

#[test]
fn a_step_the_transcript_says_twice_is_one_item_as_it_was_said_last() {
    let mut text = first(&fixture("ok"), 1);
    for (status, content) in [("ACTIVE", "o"), ("DONE", "ok")] {
        text.push_str(&format!(
            r#"{{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","status":"{status}","content":"{content}"}}"#
        ));
        text.push('\n');
    }
    let record = record(read(OK, &text));
    assert_eq!(
        words(&record),
        [
            (Role::User, "Reply with exactly the word: ok".to_owned()),
            (Role::Assistant, "ok".to_owned())
        ]
    );
    assert_eq!(record.settlement, Settlement::Settled);
}

/// Row 2 of `live/interrupted` is the model thinking before it says anything: no words, no call.
/// The turn is not settled there (review T-1881, blocker 4).
#[test]
fn a_step_of_thinking_alone_keeps_the_turn_open() {
    let record = record(read(INTERRUPTED, &first(&fixture("interrupted"), 2)));
    assert!(record.in_flight, "thinking is not an answer");
    assert_eq!(record.settlement, Settlement::InFlight);
    assert!(record.items.iter().all(|item| item.role != Role::Assistant));
    // The Escape that follows still ends it, aborted.
    let cut = self::record(read(INTERRUPTED, &first(&fixture("interrupted"), 3)));
    assert!(cut.aborted && !cut.in_flight);
}

/// The model's progress sentence beside a tool call is not the answer: a tool item stands between
/// it and the answer, where the engine clears the run the board's result is made of (blocker 5).
#[test]
fn a_progress_sentence_beside_a_tool_call_is_cut_from_the_answer_by_a_tool_item() {
    let text = fixture("tool");
    let mut rows: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    rows[1]["content"] = Value::from("Running the command now.");
    let text: String = rows.iter().map(|row| format!("{row}\n")).collect();
    let record = record(read(TOOL, &text));
    let roles: Vec<Role> = record.items.iter().map(|item| item.role).collect();
    assert_eq!(
        roles,
        [
            Role::User,
            Role::Assistant,
            Role::Tool,
            Role::Tool,
            Role::Assistant
        ]
    );
    assert_eq!(record.items.last().unwrap().text.as_ref(), "hello_agy");
    // Where the answer of the turn is cut after the last tool item.
    let after_the_last_tool: Vec<&str> = record
        .items
        .iter()
        .rev()
        .take_while(|item| item.role != Role::Tool)
        .map(|item| item.text.as_ref())
        .collect();
    assert_eq!(after_the_last_tool, ["hello_agy"]);
}

/// The second reading's probe (T-1885, 4): a thinking row whose `content` is only a space and a
/// newline is no answer; no visible word, no settled turn and no assistant item.
#[test]
fn a_step_whose_content_is_only_blanks_is_still_thinking_not_an_answer() {
    let text = first(&fixture("interrupted"), 2);
    let mut rows: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    rows[1]["content"] = Value::from(" \n");
    let text: String = rows.iter().map(|row| format!("{row}\n")).collect();
    let record = record(read(INTERRUPTED, &text));
    assert!(record.in_flight);
    assert_eq!(record.settlement, Settlement::InFlight);
    assert!(record.items.iter().all(|item| item.role != Role::Assistant));
}

/// The second reading's probe (T-1885, 5): at the prefix where the tool call is in flight and
/// the model has not answered, the progress sentence beside the call is not a complete message,
/// so no Finish can take it for the task's result.
#[test]
fn the_words_beside_a_call_in_flight_are_never_a_complete_message() {
    let text = fixture("tool");
    let mut rows: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    rows[1]["content"] = Value::from("Checking the file now.");
    let prefix: String = rows.iter().take(2).map(|row| format!("{row}\n")).collect();
    let record = record(read(TOOL, &prefix));
    assert!(record.in_flight);
    let progress = record
        .items
        .iter()
        .find(|item| item.text.as_ref() == "Checking the file now.")
        .unwrap();
    assert!(!progress.complete, "tool progress is not a finished answer");
    // The last assistant message, once the model answers, is the one complete one.
    let whole: String = rows.iter().map(|row| format!("{row}\n")).collect();
    let record = self::record(read(TOOL, &whole));
    let complete: Vec<&str> = record
        .items
        .iter()
        .filter(|item| item.role == Role::Assistant && item.complete)
        .map(|item| item.text.as_ref())
        .collect();
    assert_eq!(complete, ["hello_agy"]);
}
