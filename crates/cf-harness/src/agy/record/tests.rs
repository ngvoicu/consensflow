//! The reader against what agy 1.5.13 wrote on gpt-oss-120b-medium (`tests/fixtures/agy/live`, three
//! short runs of T-1861 in the kit's kept home, scrubbed): a plain answer, a tool call and its
//! answer, and an Escape that cut a turn before the next was asked, with the events its hooks wrote.
//! agy's own record decides a turn (T-1906): its Stop hook ends one, and the words of a model step
//! never do.

use std::fs;
use std::path::{Path, PathBuf};

use cf_base::env::Env;
use serde_json::{json, Value};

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

/// A Stop event of agy's hook for `session`, which ended the turn that began with `input`.
fn stop(session: &str, input: &str) -> String {
    format!(
        "{}\n",
        json!({"event": "Stop", "payload": {
            "conversationId": session, "lastUserInput": input, "hookEventName": "Stop",
            "terminationReason": "NO_TOOL_CALL", "fullyIdle": true, "continuationActive": false}})
    )
}

/// A home that holds the transcript of `session`, as agy keeps it, and the hooks' `events` in a
/// launch's folder of ConsensFlow's.
fn home_with(session: &str, text: &str, events: &str) -> (tempfile::TempDir, Env) {
    let home = tempfile::tempdir().unwrap();
    let file = transcript_in(home.path(), session);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, text).unwrap();
    let launch = home.path().join("integrations/agy/launch-1");
    fs::create_dir_all(&launch).unwrap();
    fs::write(launch.join("events.jsonl"), events).unwrap();
    let path = home.path().to_str().unwrap();
    let env = Env::from_vars([("HOME", path), ("CONSENSFLOW_HOME", path)]);
    (home, env)
}

fn first(text: &str, lines: usize) -> String {
    text.lines()
        .take(lines)
        .map(|line| format!("{line}\n"))
        .collect()
}

fn read(session: &str, text: &str, events: &str) -> Reading {
    let (_home, env) = home_with(session, text, events);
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

fn rows(text: &str) -> Vec<Value> {
    text.lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn joined(rows: &[Value]) -> String {
    rows.iter().map(|row| format!("{row}\n")).collect()
}

const ASK_OK: &str = "Reply with exactly the word: ok";

#[test]
fn the_transcript_is_where_agy_keeps_a_conversations_brain() {
    assert_eq!(
        transcript_in(Path::new("/h"), "c1"),
        PathBuf::from(
            "/h/.gemini/antigravity-cli/brain/c1/.system_generated/logs/transcript_full.jsonl"
        )
    );
}

/// T-1903, 4: a model step with words and no call does not end a turn; agy's Stop does.
#[test]
fn a_plain_answer_is_an_open_turn_until_agys_stop_ends_it() {
    let before = record(read(OK, &fixture("ok"), ""));
    assert_eq!(
        words(&before),
        [
            (Role::User, ASK_OK.to_owned()),
            (Role::Assistant, "ok".to_owned())
        ]
    );
    assert_eq!(before.settlement, Settlement::InFlight);
    assert!(before.in_flight);
    assert!(
        before
            .items
            .iter()
            .all(|item| !item.complete || item.role != Role::Assistant),
        "no message of an open turn is a finished answer"
    );
    let after = record(read(OK, &fixture("ok"), &stop(OK, ASK_OK)));
    assert_eq!(after.settlement, Settlement::Settled);
    assert!(!after.in_flight && !after.failed && !after.aborted);
    assert!(after.items.last().unwrap().complete);
}

#[test]
fn a_users_message_with_no_answer_yet_is_a_turn_in_flight() {
    let record = record(read(OK, &first(&fixture("ok"), 1), ""));
    assert_eq!(record.settlement, Settlement::InFlight);
    assert!(record.in_flight);
}

/// A Stop for another message, or another conversation, or one that says agy goes on, ends nothing.
#[test]
fn only_a_stop_that_names_the_turns_message_in_this_conversation_ends_it() {
    let goes_on = |active: bool, idle: bool| {
        format!(
            "{}\n",
            json!({"event": "Stop", "payload": {
                "conversationId": OK, "lastUserInput": ASK_OK, "continuationActive": active,
                "fullyIdle": idle}})
        )
    };
    for events in [
        stop(OK, "Reply with exactly the word: other"),
        stop(TOOL, ASK_OK),
        goes_on(true, true),
        goes_on(false, false),
        "not json\n".to_owned(),
    ] {
        let record = record(read(OK, &fixture("ok"), &events));
        assert!(record.in_flight, "{events:?}");
    }
    // The hook's copy of the message may break its white space as the record does not.
    let spaced = stop(OK, "Reply  with exactly\nthe word: ok");
    assert!(!record(read(OK, &fixture("ok"), &spaced)).in_flight);
}

/// A message sent twice is two turns: one Stop ends the first, and the second waits for its own.
#[test]
fn the_nth_turn_of_one_message_ends_on_the_nth_stop() {
    let mut text = fixture("ok");
    text.push_str(&joined(&[
        json!({"step_index": 2, "source": "USER_EXPLICIT", "type": "USER_INPUT", "status": "DONE",
            "content": format!("<USER_REQUEST>\n{ASK_OK}\n</USER_REQUEST>")}),
        json!({"step_index": 3, "type": "PLANNER_RESPONSE", "source": "MODEL", "status": "DONE",
            "content": "ok again"}),
    ]));
    let once = stop(OK, ASK_OK);
    assert!(record(read(OK, &text, &once)).in_flight);
    let twice = format!("{once}{once}");
    assert!(!record(read(OK, &text, &twice)).in_flight);
}

#[test]
fn a_tool_call_without_its_result_and_a_result_without_the_answer_keep_the_turn_open() {
    let text = fixture("tool");
    for lines in [2, 3] {
        let record = record(read(TOOL, &first(&text, lines), ""));
        assert!(record.in_flight, "{lines} lines");
        assert_eq!(record.settlement, Settlement::InFlight);
    }
    let call = record(read(TOOL, &first(&text, 2), ""));
    let last = call
        .last_call
        .expect("the call is the last one the record shows");
    assert_eq!(last.tool, "run_command");
    let asked = rows(&text)[0]["content"].as_str().unwrap().to_owned();
    let asked = request(&asked).to_owned();
    let done = record(read(TOOL, &text, &stop(TOOL, &asked)));
    assert_eq!(done.settlement, Settlement::Settled);
    assert_eq!(done.items.last().unwrap().text.as_ref(), "hello_agy");
}

#[test]
fn an_escape_ends_the_turn_aborted_with_no_stop_and_the_next_message_ends_on_its_stop() {
    let text = fixture("interrupted");
    let cut = record(read(INTERRUPTED, &first(&text, 3), ""));
    assert_eq!(cut.settlement, Settlement::Settled);
    assert!(cut.aborted, "the stream was interrupted");
    assert!(!cut.failed, "an Escape is no failure");
    // The recorded hooks of the same run: the Escape wrote no Stop, the next message did.
    let events = fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/agy/live/interrupted/events.jsonl"),
    )
    .unwrap();
    let after = record(read(INTERRUPTED, &text, &events));
    assert_eq!(after.settlement, Settlement::Settled);
    assert!(!after.aborted);
    assert_eq!(after.items.last().unwrap().text.as_ref(), "after");
    let unstopped = record(read(INTERRUPTED, &text, ""));
    assert!(
        unstopped.in_flight,
        "the answer after the Escape waits for its Stop"
    );
}

#[test]
fn any_other_error_step_fails_the_turn_in_agys_own_words() {
    let mut text = first(&fixture("ok"), 1);
    text.push_str(r#"{"step_index":1,"source":"SYSTEM","type":"ERROR_MESSAGE","status":"DONE","error":"model overloaded","content":"Error: model overloaded"}"#);
    text.push('\n');
    let record = record(read(OK, &text, ""));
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
        format!("{{}}\nnot json\n{event}\n{}", stop(OK, ASK_OK)),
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

/// A Stop the hooks write after the transcript was last read is met at the next look, though no
/// step came with it.
#[test]
fn a_stop_that_comes_after_the_last_step_ends_the_turn_at_the_next_look() {
    let (home, env) = home_with(OK, &fixture("ok"), "");
    let mut reader = reader(OK, &env);
    assert!(record((*reader.look(&Options::default(), 0)).clone()).in_flight);
    fs::write(
        home.path().join("integrations/agy/launch-1/events.jsonl"),
        stop(OK, ASK_OK),
    )
    .unwrap();
    let now = record((*reader.look(&Options::default(), 1)).clone());
    assert_eq!(now.settlement, Settlement::Settled);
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
    let record = record(read(OK, &text, &stop(OK, ASK_OK)));
    assert_eq!(
        words(&record),
        [
            (Role::User, ASK_OK.to_owned()),
            (Role::Assistant, "ok".to_owned())
        ]
    );
    assert_eq!(record.settlement, Settlement::Settled);
}

/// T-1903, 5: a step said again with no words any more has none: a withdrawn partial answer
/// stays out of the record.
#[test]
fn a_step_that_withdraws_its_words_leaves_no_item() {
    let mut text = first(&fixture("ok"), 1);
    text.push_str(&joined(&[
        json!({"step_index": 1, "type": "PLANNER_RESPONSE", "source": "MODEL", "status": "ACTIVE",
            "content": "Discarded interim text."}),
        json!({"step_index": 1, "type": "PLANNER_RESPONSE", "source": "MODEL", "status": "DONE",
            "content": "", "thinking": "Still working."}),
        json!({"step_index": 2, "type": "PLANNER_RESPONSE", "source": "MODEL", "status": "DONE",
            "content": "The total is seven."}),
    ]));
    let record = record(read(OK, &text, &stop(OK, ASK_OK)));
    assert_eq!(
        words(&record),
        [
            (Role::User, ASK_OK.to_owned()),
            (Role::Assistant, "The total is seven.".to_owned())
        ]
    );
}

/// Row 2 of `live/interrupted` is the model thinking before it says anything: no words, no call.
/// The turn is not settled there (review T-1881, blocker 4).
#[test]
fn a_step_of_thinking_alone_keeps_the_turn_open() {
    let record = record(read(INTERRUPTED, &first(&fixture("interrupted"), 2), ""));
    assert!(record.in_flight, "thinking is not an answer");
    assert_eq!(record.settlement, Settlement::InFlight);
    assert!(record.items.iter().all(|item| item.role != Role::Assistant));
    // The Escape that follows still ends it, aborted.
    let cut = self::record(read(INTERRUPTED, &first(&fixture("interrupted"), 3), ""));
    assert!(cut.aborted && !cut.in_flight);
}

/// T-1903, 5: the words beside a tool call are progress, kept in no item: the tool item stands
/// where the call is, and the answer after its result is the only assistant message.
#[test]
fn the_words_beside_a_call_are_progress_and_no_item_at_all() {
    let mut steps = rows(&fixture("tool"));
    steps[1]["content"] = Value::from("Checking the file now.");
    let asked = request(steps[0]["content"].as_str().unwrap()).to_owned();
    let prefix = joined(&steps[..2]);
    let open = record(read(TOOL, &prefix, ""));
    assert!(open.in_flight);
    assert!(open
        .items
        .iter()
        .all(|item| item.text.as_ref() != "Checking the file now."));
    let whole = record(read(TOOL, &joined(&steps), &stop(TOOL, &asked)));
    let roles: Vec<Role> = whole.items.iter().map(|item| item.role).collect();
    assert_eq!(roles, [Role::User, Role::Tool, Role::Tool, Role::Assistant]);
    let complete: Vec<&str> = whole
        .items
        .iter()
        .filter(|item| item.role == Role::Assistant && item.complete)
        .map(|item| item.text.as_ref())
        .collect();
    assert_eq!(complete, ["hello_agy"]);
}

/// T-1903, 5: the progress a call step gains after its result row was written does not move into
/// the answer: it has no item, wherever the transcript says it.
#[test]
fn progress_a_call_step_gains_after_its_result_is_not_the_answer() {
    let mut steps = rows(&fixture("tool"));
    let asked = request(steps[0]["content"].as_str().unwrap()).to_owned();
    let mut under_way = steps[1].clone();
    under_way["status"] = json!("ACTIVE");
    steps[1]["content"] = json!("Checking the file now.");
    let text = joined(&[
        steps[0].clone(),
        under_way,
        steps[2].clone(),
        steps[1].clone(),
        steps[3].clone(),
    ]);
    let record = record(read(TOOL, &text, &stop(TOOL, &asked)));
    assert!(record
        .items
        .iter()
        .all(|item| item.text.as_ref() != "Checking the file now."));
    assert_eq!(record.items.last().unwrap().text.as_ref(), "hello_agy");
}

/// T-1903, 5 (main does this too for consecutive snippets): of two assistant messages with no
/// tool between, the result is the last; the earlier one is progress.
#[test]
fn the_result_is_the_last_assistant_message_of_the_turn() {
    let mut text = first(&fixture("ok"), 1);
    text.push_str(&joined(&[
        json!({"step_index": 1, "type": "PLANNER_RESPONSE", "source": "MODEL", "status": "DONE",
            "content": "I am checking the figures."}),
        json!({"step_index": 2, "type": "PLANNER_RESPONSE", "source": "MODEL", "status": "DONE",
            "content": "The total is seven."}),
    ]));
    let record = record(read(OK, &text, &stop(OK, ASK_OK)));
    let said: Vec<(&str, bool, bool)> = record
        .items
        .iter()
        .filter(|item| item.role == Role::Assistant)
        .map(|item| (item.text.as_ref(), item.commentary, item.complete))
        .collect();
    assert_eq!(
        said,
        [
            ("I am checking the figures.", true, true),
            ("The total is seven.", false, true)
        ]
    );
}

/// The second reading's probe (T-1885, 4): a thinking row whose `content` is only a space and a
/// newline is no answer; no visible word, no settled turn and no assistant item.
#[test]
fn a_step_whose_content_is_only_blanks_is_still_thinking_not_an_answer() {
    let mut steps = rows(&first(&fixture("interrupted"), 2));
    steps[1]["content"] = Value::from(" \n");
    let record = record(read(INTERRUPTED, &joined(&steps), ""));
    assert!(record.in_flight);
    assert_eq!(record.settlement, Settlement::InFlight);
    assert!(record.items.iter().all(|item| item.role != Role::Assistant));
}

const OPENING_WORDS: &str =
    "This window was opened by ConsensFlow. Reply with exactly the word: ready";

fn opening_rows() -> Vec<Value> {
    vec![
        json!({"step_index": 0, "source": "USER_EXPLICIT", "type": "USER_INPUT", "status": "DONE",
            "content": format!("<USER_REQUEST>\n{OPENING_WORDS}\n</USER_REQUEST>")}),
        json!({"step_index": 1, "type": "PLANNER_RESPONSE", "source": "MODEL", "status": "DONE",
            "content": "ready"}),
    ]
}

/// T-1903, 17: the window's opening exchange (the constant prompt it is opened on and agy's reply)
/// is no turn of any task: it is in the record as no item, its reply is no result and no proof of
/// a delivery, and it still holds the window as work until agy's Stop for it.
#[test]
fn the_opening_exchange_is_no_item_and_its_reply_no_result() {
    let text = joined(&opening_rows());
    let open = record(read(OK, &text, ""));
    assert!(open.items.is_empty(), "{:?}", words(&open));
    assert!(
        open.in_flight,
        "the window is at work on it until agy's Stop"
    );
    let over = record(read(OK, &text, &stop(OK, OPENING_WORDS)));
    assert!(over.items.is_empty() && !over.in_flight);
    assert_eq!(over.settlement, Settlement::Settled);
}

/// The board's message after the opening begins the turn of the task; the opening's reply stays out
/// of the result, and the window resumed on a conversation that holds turns of its own has them.
#[test]
fn a_board_turn_after_the_opening_is_the_turn_of_the_task() {
    let brief = "[ConsensFlow m-7 · T-1 · task from @chief]\nReport the answer.";
    let mut steps = opening_rows();
    steps.extend([
        json!({"step_index": 2, "source": "USER_EXPLICIT", "type": "USER_INPUT", "status": "DONE",
            "content": format!("<USER_REQUEST>\n{brief}\n</USER_REQUEST>")}),
        json!({"step_index": 3, "type": "PLANNER_RESPONSE", "source": "MODEL", "status": "DONE",
            "content": "The answer is seven."}),
    ]);
    let text = joined(&steps);
    let opening_over = stop(OK, OPENING_WORDS);
    let running = record(read(OK, &text, &opening_over));
    assert_eq!(
        words(&running),
        [
            (Role::User, brief.to_owned()),
            (Role::Assistant, "The answer is seven.".to_owned())
        ]
    );
    assert!(running.in_flight, "its words are no end: agy's Stop is");
    let both = format!("{opening_over}{}", stop(OK, brief));
    let done = record(read(OK, &text, &both));
    assert!(!done.in_flight && done.items.last().unwrap().complete);
    // A Stop of the board's message, by its header, ends the turn though its words are cut short.
    let by_header = format!(
        "{opening_over}{}",
        stop(
            OK,
            "[ConsensFlow m-7 · T-1 · task from @chief] the same, in other words"
        )
    );
    assert!(!record(read(OK, &text, &by_header)).in_flight);
}

// ---- round 2 (T-1906): a turn is told by ConsensFlow's header, never the whole text ----

/// A board paste of `lines` lines as the record holds it (the header first), and the same
/// message as the Stop hook's `lastUserInput` where agy's copy differs from the pasted bytes.
fn board_paste(lines: usize) -> String {
    let mut text = String::from("[ConsensFlow m-9 · T-2 · task from @chief]\n");
    for n in 0..lines {
        text.push_str(&format!("line {n} of a long brief  \n"));
    }
    text
}

fn answered(brief: &str) -> String {
    joined(&[
        json!({"step_index": 0, "source": "USER_EXPLICIT", "type": "USER_INPUT", "status": "DONE",
            "content": format!("<USER_REQUEST>\n{brief}\n</USER_REQUEST>")}),
        json!({"step_index": 1, "type": "PLANNER_RESPONSE", "source": "MODEL", "status": "DONE",
            "content": "Done."}),
    ])
}

/// The Stop's copy of a long paste may be re-ended with CRLF, stripped of its trailing spaces, or
/// cut short: its header line still ties it to the message.
#[test]
fn a_long_paste_the_stop_copies_with_crlf_stripped_or_cut_short_is_still_its_message() {
    let brief = board_paste(60);
    let transcript = answered(&brief);
    let crlf = brief.replace('\n', "\r\n");
    let stripped: String = brief
        .lines()
        .map(|line| format!("{}\n", line.trim_end()))
        .collect();
    let cut: String = brief
        .lines()
        .take(12)
        .map(|line| format!("{line}\n"))
        .collect();
    let header_only = "[ConsensFlow m-9 · T-2 · task from @chief]".to_owned();
    for copy in [crlf, stripped, cut, header_only] {
        let record = record(read(OK, &transcript, &stop(OK, &copy)));
        assert!(!record.in_flight, "{copy:?}");
        assert_eq!(record.lines.unmatched_stops, 0);
    }
}

/// A message with no header is told by its first line, a truncated copy included.
#[test]
fn a_message_with_no_header_is_told_by_its_first_line_not_its_whole_text() {
    let said = "Please check the totals\nand then the totals again\nuntil they agree";
    let transcript = answered(said);
    for copy in [
        "Please check the totals\r\nand then",
        "Please check the totals",
        "Please check the tot",
    ] {
        let record = record(read(OK, &transcript, &stop(OK, copy)));
        assert!(!record.in_flight, "{copy:?}");
    }
}

/// A Stop tied to no message of the record leaves the turn in flight and is counted once for the
/// engine to tell (`Lines::unmatched_stops`); one tied to its message is no such Stop.
#[test]
fn a_stop_tied_to_no_message_leaves_the_turn_open_and_is_counted() {
    let transcript = answered(&board_paste(3));
    let unmatched = stop(OK, "something else entirely");
    let open = record(read(OK, &transcript, &unmatched));
    assert!(open.in_flight);
    assert_eq!(open.lines.unmatched_stops, 1);
    // The same Stop twice is two.
    let twice = format!("{unmatched}{unmatched}");
    assert_eq!(
        record(read(OK, &transcript, &twice)).lines.unmatched_stops,
        2
    );
    // Its own Stop beside it ends the turn: nothing is left to tell.
    let both = format!("{unmatched}{}", stop(OK, &board_paste(3)));
    let over = record(read(OK, &transcript, &both));
    assert!(!over.in_flight);
    assert_eq!(over.lines.unmatched_stops, 0);
}
