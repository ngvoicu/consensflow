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
fn a_conversation_with_no_transcript_yet_is_a_record_not_there() {
    let home = tempfile::tempdir().unwrap();
    let env = Env::from_vars([("HOME", home.path().to_str().unwrap())]);
    let reading = (*reader(OK, &env).look(&Options::default(), 0)).clone();
    assert!(matches!(reading, Reading::Missing(_)), "{reading:?}");
}

#[test]
fn a_hooks_word_of_a_transcript_outside_agys_folder_of_the_home_is_never_read() {
    // A hook names a file outside the brain of the home agy runs on: it is no transcript, and the
    // home is read, which holds none (T-2628, 8).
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
    assert!(matches!(reading, Reading::Missing(_)), "{reading:?}");
    assert_eq!(transcript_kept(&env, OK), Ok(false));
}

/// A conversation's folder in agy's brain that is a link leads nowhere the reader goes: its
/// transcript is none (T-2628, 8).
#[cfg(unix)]
#[test]
fn a_brain_folder_that_is_a_link_holds_no_transcript() {
    let home = tempfile::tempdir().unwrap();
    let elsewhere = home.path().join("elsewhere");
    let real = transcript_in(&elsewhere, OK);
    fs::create_dir_all(real.parent().unwrap()).unwrap();
    fs::write(&real, fixture("ok")).unwrap();
    let brain = home.path().join(".gemini/antigravity-cli/brain");
    fs::create_dir_all(&brain).unwrap();
    std::os::unix::fs::symlink(
        elsewhere.join(".gemini/antigravity-cli/brain").join(OK),
        brain.join(OK),
    )
    .unwrap();
    let path = home.path().to_str().unwrap();
    let env = Env::from_vars([("HOME", path), ("CONSENSFLOW_HOME", path)]);
    assert_eq!(transcript_kept(&env, OK), Ok(false));
    let reading = (*reader(OK, &env).look(&Options::default(), 0)).clone();
    assert!(matches!(reading, Reading::Missing(_)), "{reading:?}");
}

/// A transcript of white space alone is none kept: its window opens afresh (T-2628, 11).
#[test]
fn a_transcript_of_white_space_alone_is_not_kept() {
    let (_home, env) = home_with(OK, " \t\r\n  \n", "");
    assert_eq!(transcript_kept(&env, OK), Ok(false));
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
            ("I am checking the figures.", true, false),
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
        assert!(record.lines.unmatched_stops.is_empty());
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
    assert_eq!(open.lines.unmatched_stops.len(), 1);
    // The same Stop twice is two.
    let twice = format!("{unmatched}{unmatched}");
    assert_eq!(
        record(read(OK, &transcript, &twice))
            .lines
            .unmatched_stops
            .len(),
        2
    );
    // Its own Stop beside it ends the turn: nothing is left to tell.
    let both = format!("{unmatched}{}", stop(OK, &board_paste(3)));
    let over = record(read(OK, &transcript, &both));
    assert!(!over.in_flight);
    assert!(over.lines.unmatched_stops.is_empty());
}

// ---- round 3 (T-1930, T-1929's findings 4, 5 and 18) ----

fn user_row(step: usize, words: &str) -> Value {
    json!({"step_index": step, "source": "USER_EXPLICIT", "type": "USER_INPUT", "status": "DONE",
        "content": format!("<USER_REQUEST>\n{words}\n</USER_REQUEST>")})
}

fn said_row(step: usize, words: &str) -> Value {
    json!({"step_index": step, "type": "PLANNER_RESPONSE", "source": "MODEL", "status": "DONE",
        "content": words})
}

fn no_answer_is_complete(record: &Record) -> bool {
    record
        .items
        .iter()
        .all(|item| item.role != Role::Assistant || !item.complete)
}

const BRIEF: &str = "[ConsensFlow m-9 · T-2 · task from @chief]\nCount the lines.";

/// 4: a line that merely begins with the board's message number is no header: a Stop for it
/// ends nothing of the board's turn, and is counted as one the record cannot tie.
#[test]
fn a_line_that_merely_begins_with_the_message_number_is_not_the_board_message() {
    let transcript = joined(&[user_row(0, BRIEF), said_row(1, "I am checking.")]);
    let typed = stop(OK, "[ConsensFlow m-9 is the number I was asking about.");
    let open = record(read(OK, &transcript, &typed));
    assert!(open.in_flight);
    assert_eq!(open.lines.unmatched_stops.len(), 1);
    assert!(no_answer_is_complete(&open));
}

/// 4: a person's typed line after the board's message, answered and stopped, is no end of the
/// board's turn, and what it says is no part of what the engine reads.
#[test]
fn a_typed_line_after_the_board_message_neither_ends_its_turn_nor_is_read() {
    let transcript = joined(&[
        user_row(0, BRIEF),
        said_row(1, "I am checking."),
        user_row(2, "Which window am I in?"),
        said_row(3, "This is the worker window."),
    ]);
    let typed = stop(OK, "Which window am I in?");
    // The person's Stop ends nothing with a result (it ends the board's turn with none, finding
    // 22): what the person's turn said is never the task's answer.
    let open = record(read(OK, &transcript, &typed));
    assert!(no_answer_is_complete(&open));
    assert_eq!(
        words(&open),
        [
            (Role::User, BRIEF.to_owned()),
            (Role::Assistant, "I am checking.".to_owned())
        ]
    );
    // Its own Stop ends it, with the words it said and none of the person's.
    let both = format!("{typed}{}", stop(OK, BRIEF));
    let over = record(read(OK, &transcript, &both));
    assert!(!over.in_flight);
    assert_eq!(over.items.last().unwrap().text.as_ref(), "I am checking.");
    assert!(over.items.last().unwrap().complete);
}

/// 4: a Stop copies the beginning of a message's first line, never more: one that goes on past it
/// is another message's.
#[test]
fn a_stop_whose_first_line_goes_on_past_the_messages_is_another_messages() {
    let transcript = joined(&[user_row(0, "Plan\nUse Monday."), said_row(1, "Starting.")]);
    let record = record(read(
        OK,
        &transcript,
        &stop(OK, "Planning a lunch for Tuesday"),
    ));
    assert!(record.in_flight);
    assert_eq!(record.lines.unmatched_stops.len(), 1);
}

/// 5: a turn Escape stopped gives no result, whatever progress it said.
#[test]
fn a_turn_stopped_by_escape_has_no_complete_answer() {
    let error = rows(&fixture("interrupted"))
        .into_iter()
        .find(|step| step["type"] == "ERROR_MESSAGE")
        .unwrap();
    let mut error = error;
    error["step_index"] = json!(2);
    let transcript = joined(&[
        user_row(0, BRIEF),
        said_row(1, "I am reviewing the totals."),
        error,
    ]);
    let record = record(read(OK, &transcript, ""));
    assert!(record.aborted && !record.in_flight);
    assert!(no_answer_is_complete(&record));
}

/// 5: a Stop that comes before the record's answer to the last tool result ends nothing yet; the
/// answer, once written, is the result and the progress before the tool is not.
#[test]
fn a_stop_before_the_answer_to_the_last_tool_result_is_no_end_yet() {
    let tool = rows(&fixture("tool"));
    let brief_stop = stop(OK, BRIEF);
    let mut steps = vec![user_row(0, BRIEF), said_row(1, "I am reading the file.")];
    for (place, mut step) in tool[1..3].iter().cloned().enumerate() {
        step["step_index"] = json!(2 + place);
        steps.push(step);
    }
    let behind = record(read(OK, &joined(&steps), &brief_stop));
    assert!(behind.in_flight);
    assert!(no_answer_is_complete(&behind));
    let mut answer = tool[3].clone();
    answer["step_index"] = json!(4);
    steps.push(answer);
    let over = record(read(OK, &joined(&steps), &brief_stop));
    assert!(!over.in_flight);
    let last = over.items.last().unwrap();
    assert_eq!(last.text.as_ref(), "hello_agy");
    assert!(last.complete);
    assert!(
        over.items
            .iter()
            .filter(|item| item.role == Role::Assistant)
            .filter(|item| item.complete)
            .count()
            == 1
    );
}

/// Seen live (agy 1.5.20, T-2495): asked to end on a tool call, the model answered its result
/// with a step of newlines alone and agy wrote its Stop. That step is the turn's answer, one with
/// no words, which the engine says in its own words; the task is not left working in silence.
#[test]
fn a_blank_step_that_answers_a_tool_result_ends_the_turn_with_no_words() {
    let mut steps = vec![user_row(0, BRIEF)];
    steps.extend(tool_pair(1));
    steps.push(said_row(3, "\n\n"));
    let open = record(read(OK, &joined(&steps), ""));
    assert!(open.in_flight && no_answer_is_complete(&open));
    let over = record(read(OK, &joined(&steps), &stop(OK, BRIEF)));
    assert!(!over.in_flight && !over.failed);
    assert_eq!(over.settlement, Settlement::Settled);
    let last = over.items.last().unwrap();
    assert_eq!((last.role, last.complete), (Role::Assistant, true));
    assert_eq!(last.text.trim(), "");
    // Still being written, it is no answer yet.
    steps[3]["status"] = json!("ACTIVE");
    assert!(no_answer_is_complete(&record(read(
        OK,
        &joined(&steps),
        &stop(OK, BRIEF)
    ))));
}

/// 5: of a turn's assistant messages only the last is complete, and not before the turn's Stop; a
/// later user message never makes an earlier one complete.
#[test]
fn a_later_user_message_never_completes_earlier_progress() {
    let transcript = joined(&[
        user_row(0, BRIEF),
        said_row(1, "I am checking the figures."),
        user_row(2, "What time is it?"),
    ]);
    let open = record(read(OK, &transcript, ""));
    assert!(open.in_flight);
    assert!(no_answer_is_complete(&open));
}

/// 18: each unmatched Stop is told by its own identity, which stays the same look after look; a
/// Stop that names no input is one of them.
#[test]
fn an_unmatched_stop_has_an_identity_that_stays_and_one_with_no_input_is_one() {
    let transcript = joined(&[user_row(0, BRIEF), said_row(1, "I am checking.")]);
    let none = format!(
        "{}\n",
        json!({"event": "Stop", "payload": {"conversationId": OK, "hookEventName": "Stop",
            "fullyIdle": true, "continuationActive": false}})
    );
    let events = format!("{}{none}", stop(OK, "[Pasted text #1 +40 lines]"));
    let first = record(read(OK, &transcript, &events));
    let second = record(read(OK, &transcript, &events));
    assert_eq!(first.lines.unmatched_stops.len(), 2);
    assert_eq!(first.lines.unmatched_stops, second.lines.unmatched_stops);
    assert_ne!(
        first.lines.unmatched_stops[0],
        first.lines.unmatched_stops[1]
    );
}

/// 4: a Windows console carries the header's middle dot as ASCII, and the header is still the
/// board's, by its id and a mark after it.
#[test]
fn a_header_whose_separator_a_console_carried_as_ascii_is_still_the_board_message() {
    let carried = "[ConsensFlow m-9 | T-2 | task from @chief]\nCount the lines.";
    let transcript = joined(&[user_row(0, carried), said_row(1, "Seven.")]);
    let over = record(read(OK, &transcript, &stop(OK, carried)));
    assert!(!over.in_flight);
    assert_eq!(over.items.last().unwrap().text.as_ref(), "Seven.");
}

// ---- T-1939's dropped-connection probe: agy's own retries are no failure ----

fn retry_row(step: usize, attempt: usize) -> Value {
    json!({"step_index": step, "source": "SYSTEM", "type": "ERROR_MESSAGE", "status": "DONE",
        "error": format!("API error (attempt {attempt}): request failed: Post \"http://127.0.0.1:63941/v1/chat/completions\": dial tcp 127.0.0.1:63941: connect: connection refused")})
}

/// With its model endpoint refused agy writes an error step for each of its own retries while it
/// still runs: none of them fails the turn, and the turn stays in flight (no Stop, no end).
#[test]
fn an_error_step_that_is_one_of_agys_own_retries_is_no_failed_turn_before_its_stop() {
    let mut steps = vec![user_row(0, BRIEF)];
    for attempt in 1..=8 {
        steps.push(retry_row(attempt, attempt));
        let open = record(read(OK, &joined(&steps), ""));
        assert!(open.in_flight && !open.failed, "after attempt {attempt}");
        assert_eq!(open.settlement, Settlement::InFlight);
    }
    // Its own Stop after the last of them ends the turn, failed in agy's words (N35).
    let over = record(read(OK, &joined(&steps), &stop(OK, BRIEF)));
    assert!(!over.in_flight && over.failed);
}

/// N35 (T-1955), 1 and 2: any error step before the turn's own Stop is a turn at work; at the Stop
/// a turn whose last step is an error reads failed and settled, in agy's words (a retry notice, a
/// model step with status ERROR and any other error included).
#[test]
fn an_error_step_is_a_turn_at_work_until_the_stop_and_a_failed_one_at_it() {
    let other = json!({"step_index": 1, "source": "SYSTEM", "type": "ERROR_MESSAGE",
        "status": "DONE", "error": "Quota exceeded for this model"});
    let steps = joined(&[user_row(0, BRIEF), other]);
    let working = record(read(OK, &steps, ""));
    assert!(working.in_flight && !working.failed);
    let over = record(read(OK, &steps, &stop(OK, BRIEF)));
    assert!(over.failed && !over.in_flight);
    assert_eq!(over.settlement, Settlement::Settled);
    assert_eq!(
        over.failure.as_deref(),
        Some("Quota exceeded for this model")
    );
    // The last of agy's own retries, then its Stop.
    let retries = joined(&[user_row(0, BRIEF), retry_row(1, 1), retry_row(2, 2)]);
    let over = record(read(OK, &retries, &stop(OK, BRIEF)));
    assert!(over.failed && !over.in_flight);
    // A step after the error (agy went on and answered) leaves no failure at the Stop.
    let recovered = joined(&[user_row(0, BRIEF), retry_row(1, 1), said_row(2, "Seven.")]);
    let over = record(read(OK, &recovered, &stop(OK, BRIEF)));
    assert!(!over.failed && !over.in_flight);
    assert_eq!(over.items.last().unwrap().text.as_ref(), "Seven.");
    // A cut stream's last failed model step at its Stop (the same end, seen with a hook).
    let mut cut = vec![user_row(0, BRIEF)];
    cut.push(cut_row(1));
    cut.push(retry_row(2, 1));
    cut.push(cut_row(3));
    let over = record(read(OK, &joined(&cut), &stop(OK, BRIEF)));
    assert!(over.failed && !over.in_flight);
    assert!(no_answer_is_complete(&over));
}

fn cut_row(step: usize) -> Value {
    json!({"step_index": step, "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "ERROR",
        "model": "fake-model", "content": "Partial answer",
        "error": "stream reading error: read tcp 127.0.0.1:64800->127.0.0.1:63940: read: connection reset by peer"})
}

fn cut_retry(step: usize, attempt: usize) -> Value {
    json!({"step_index": step, "source": "SYSTEM", "type": "ERROR_MESSAGE", "status": "DONE",
        "error": format!("API error (attempt {attempt}): stream reading error: connection reset by peer")})
}

/// T-1939: with its stream cut agy writes a failed model step and then the notice of its retry; the
/// last model step with no notice after it is its end: the turn fails in agy's words, and the
/// partial answer is no result.
#[test]
fn a_cut_stream_whose_last_failed_step_has_no_retry_after_it_fails_the_turn() {
    let mut steps = vec![user_row(0, BRIEF)];
    for attempt in 1..=8 {
        steps.push(cut_row(steps.len()));
        steps.push(cut_retry(steps.len(), attempt));
        let retrying = record(read(OK, &joined(&steps), ""));
        assert!(
            retrying.in_flight && !retrying.failed,
            "after attempt {attempt}"
        );
    }
    steps.push(cut_row(steps.len()));
    let over = record(read(OK, &joined(&steps), ""));
    assert!(over.failed && !over.in_flight);
    assert_eq!(over.settlement, Settlement::Settled);
    assert!(over
        .failure
        .as_deref()
        .is_some_and(|words| words.contains("connection reset by peer")));
    assert!(no_answer_is_complete(&over));
}

// ---- round 2 of T-1930 (T-1989's findings 21 and 22) ----

fn tool_pair(first: usize) -> Vec<Value> {
    let tool = rows(&fixture("tool"));
    let mut call = tool[1].clone();
    let mut result = tool[2].clone();
    call["step_index"] = json!(first);
    result["step_index"] = json!(first + 1);
    vec![call, result]
}

/// 21: an error after a tool step (a tool call, its result, then agy's errors with no model step)
/// is the turn's last step at the Stop: it fails in agy's words, and is no record running behind.
#[test]
fn an_error_after_a_tool_step_fails_the_turn_at_the_stop() {
    let mut steps = vec![user_row(0, BRIEF)];
    steps.extend(tool_pair(1));
    steps.push(retry_row(3, 1));
    steps.push(retry_row(4, 2));
    let text = joined(&steps);
    assert!(record(read(OK, &text, "")).in_flight);
    let over = record(read(OK, &text, &stop(OK, BRIEF)));
    assert!(over.failed && !over.in_flight);
    assert_eq!(over.settlement, Settlement::Settled);
    // A tool result with no error after it is still a record running behind.
    let mut behind = vec![user_row(0, BRIEF)];
    behind.extend(tool_pair(1));
    assert!(record(read(OK, &joined(&behind), &stop(OK, BRIEF))).in_flight);
}

/// 22: a person's line typed while the board's turn is at work, answered and stopped by its own
/// Stop: agy runs one turn at a time, so the board's turn is over, with no result, and the engine
/// is told (`Lines::ended_without_result`).
#[test]
fn a_later_turns_own_stop_ends_the_task_turn_with_no_result() {
    let transcript = joined(&[
        user_row(0, BRIEF),
        said_row(1, "I am checking."),
        user_row(2, "Which window am I in?"),
        said_row(3, "This is the worker window."),
    ]);
    let typed = stop(OK, "Which window am I in?");
    let over = record(read(OK, &transcript, &typed));
    assert!(!over.in_flight);
    assert_eq!(over.settlement, Settlement::Settled);
    assert!(no_answer_is_complete(&over));
    assert_eq!(
        words(&over),
        [
            (Role::User, BRIEF.to_owned()),
            (Role::Assistant, "I am checking.".to_owned())
        ]
    );
    assert_eq!(
        over.lines.ended_without_result,
        [9],
        "it names the board message"
    );
    // Before that Stop the person's turn is at work.
    let working = record(read(OK, &transcript, ""));
    assert!(working.in_flight && working.lines.ended_without_result.is_empty());
    // With the board turn's own Stop there is a result and nothing to tell.
    let both = format!("{typed}{}", stop(OK, BRIEF));
    let done = record(read(OK, &transcript, &both));
    assert!(done.lines.ended_without_result.is_empty());
    assert!(done.items.last().unwrap().complete);
}

/// agy's home is its profile on Windows (where `HOME` is ignored) and `HOME` elsewhere: the root
/// the kit guards and the root the daemon reads are the same (T-2524, 5).
#[test]
fn agys_home_is_its_profile_on_windows_and_home_elsewhere() {
    let vars = |os: &str| {
        Env::from_vars([
            ("OS", os),
            ("HOME", "/the/home"),
            ("USERPROFILE", "/the/profile"),
        ])
    };
    assert_eq!(agy_home(&vars("Windows_NT")).unwrap(), "/the/profile");
    #[cfg(not(windows))]
    assert_eq!(agy_home(&vars("Darwin")).unwrap(), "/the/home");
    // A Windows environment with no profile falls back to what the home says.
    let bare = Env::from_vars([("OS", "Windows_NT"), ("HOME", "/the/home")]);
    assert_eq!(agy_home(&bare).unwrap(), "/the/home");
}

// ---- T-2585: a resumed window's history, before what its hooks saw begin ----

/// An invocation event of agy's hook for `session`, begun when the transcript held `steps` steps
/// (`initialNumSteps`: one more than the step of the user's message it answers).
fn invoked(session: &str, steps: u64) -> String {
    format!(
        "{}\n",
        json!({"event": "PreInvocation", "payload": {
            "conversationId": session, "hookEventName": "PreInvocation",
            "initialNumSteps": steps, "invocationNum": 0}})
    )
}

/// A conversation resumed in a new launch: an earlier launch's opening and a board turn it never
/// saw end (its Stops went with its folder), then this launch's own opening at `steps[0]`.
fn resumed_rows() -> Vec<Value> {
    let mut rows = opening_rows();
    rows.extend([user_row(2, BRIEF), said_row(3, "I am checking.")]);
    rows.extend([user_row(4, OPENING_WORDS), said_row(5, "ready")]);
    rows
}

/// The turns before the first step this launch's hooks saw begin are history: over, with no
/// answer complete, never ended with no result and never tied to a Stop; this launch's opening is
/// the first of its words the hooks saw, and ends on its one Stop.
#[test]
fn history_before_what_the_hooks_saw_is_over_and_silent() {
    let text = joined(&resumed_rows());
    let events = format!("{}{}", invoked(OK, 5), stop(OK, OPENING_WORDS));
    let resumed = record(read(OK, &text, &events));
    assert!(!resumed.in_flight, "the resumed window is at rest");
    assert_eq!(resumed.settlement, Settlement::Settled);
    assert!(resumed.lines.ended_without_result.is_empty());
    assert!(resumed.lines.unmatched_stops.is_empty());
    assert!(no_answer_is_complete(&resumed));
}

/// The resumed opening exchange is the second of its words in the transcript and the only one
/// the hooks saw: its own Stop ends it.
#[test]
fn a_resumed_opening_exchange_ends_on_its_own_stop() {
    let mut rows = opening_rows();
    rows.extend([user_row(2, OPENING_WORDS), said_row(3, "ready")]);
    let text = joined(&rows);
    let events = format!("{}{}", invoked(OK, 3), stop(OK, OPENING_WORDS));
    assert!(!record(read(OK, &text, &events)).in_flight);
    // Before its Stop it is at work.
    assert!(record(read(OK, &text, &invoked(OK, 3))).in_flight);
}

/// A person's line typed in a resumed window, answered and stopped, ends no turn of history
/// with no result: that turn was over before the launch.
#[test]
fn a_typed_line_after_a_resume_ends_no_turn_of_history() {
    let mut rows = resumed_rows();
    rows.extend([
        user_row(6, "Which window am I in?"),
        said_row(7, "This is the worker window."),
    ]);
    let text = joined(&rows);
    let events = format!(
        "{}{}{}{}",
        invoked(OK, 5),
        stop(OK, OPENING_WORDS),
        invoked(OK, 7),
        stop(OK, "Which window am I in?")
    );
    let over = record(read(OK, &text, &events));
    assert!(!over.in_flight);
    assert!(over.lines.ended_without_result.is_empty());
    assert!(over.lines.unmatched_stops.is_empty());
}

/// A board turn this launch saw begin and a person's later line ended with no result names its
/// board message, whatever came before the launch.
#[test]
fn a_turn_of_this_launch_ended_by_a_later_one_names_its_board_message() {
    let mut rows = resumed_rows();
    let brief = "[ConsensFlow m-12 · T-4 · task from @chief]\nCount again.";
    rows.extend([
        user_row(6, brief),
        said_row(7, "Counting."),
        user_row(8, "Which window am I in?"),
        said_row(9, "This is the worker window."),
    ]);
    let text = joined(&rows);
    let events = format!(
        "{}{}{}{}{}",
        invoked(OK, 5),
        stop(OK, OPENING_WORDS),
        invoked(OK, 7),
        invoked(OK, 9),
        stop(OK, "Which window am I in?")
    );
    let over = record(read(OK, &text, &events));
    assert!(!over.in_flight);
    assert_eq!(over.lines.ended_without_result, [12]);
}

/// A child agent's events (another conversation, its root this one) say nothing of what this
/// conversation's hooks saw.
#[test]
fn a_child_conversations_events_set_no_history() {
    let text = joined(&resumed_rows());
    let child = format!(
        "{}\n",
        json!({"event": "PreInvocation", "payload": {
            "conversationId": "child-1", "rootConversationId": OK,
            "hookEventName": "PreInvocation", "initialNumSteps": 1, "invocationNum": 0}})
    );
    let events = format!("{child}{}{}", invoked(OK, 5), stop(OK, OPENING_WORDS));
    let resumed = record(read(OK, &text, &events));
    assert!(
        !resumed.in_flight,
        "the child's step count is not this conversation's"
    );
}

/// Events with no step count leave the reader as it was: every turn is read.
#[test]
fn events_with_no_step_count_leave_every_turn_read() {
    let text = joined(&resumed_rows());
    let resumed = record(read(OK, &text, &stop(OK, OPENING_WORDS)));
    assert!(
        resumed.in_flight,
        "the board turn is not over with no word of the hooks"
    );
}

// ---- T-2606: a resumed launch writes down where it began ----

/// The line a resumed launch writes first in its events file: its conversation, and one more
/// than the largest step its transcript held as the launch was planned.
fn mark(session: &str, steps: u64) -> String {
    format!(
        "{}\n",
        json!({"event": "Resumed", "resumed": {"conversation": session, "steps": steps}})
    )
}

/// A home whose transcript of `session` is `text`, each of `launches` a launch folder's events.
fn home_of_launches(session: &str, text: &str, launches: &[&str]) -> (tempfile::TempDir, Env) {
    let (home, env) = home_with(session, text, launches.first().copied().unwrap_or(""));
    for (at, events) in launches.iter().enumerate().skip(1) {
        let launch = home
            .path()
            .join(format!("integrations/agy/launch-{}", at + 1));
        fs::create_dir_all(&launch).unwrap();
        fs::write(launch.join("events.jsonl"), events).unwrap();
    }
    (home, env)
}

fn read_launches(session: &str, text: &str, launches: &[&str]) -> Record {
    let (_home, env) = home_of_launches(session, text, launches);
    let mut reader = reader(session, &env);
    record((*reader.look(&Options::default(), 0)).clone())
}

/// With no opening turn, a resumed window has no event when it opens: its mark alone says where
/// it began. Every turn before it is history, the last one too (its Stop went with an earlier
/// launch's folder), and the window is at rest with no turn made.
#[test]
fn a_resumed_launch_with_no_event_yet_reads_its_old_turns_as_history_and_is_at_rest() {
    let text = joined(&[user_row(0, BRIEF), said_row(1, "I am checking.")]);
    let resumed = record(read(OK, &text, &mark(OK, 2)));
    assert!(!resumed.in_flight, "the resumed window is at rest");
    assert_eq!(resumed.settlement, Settlement::Settled);
    assert!(resumed.lines.ended_without_result.is_empty());
    assert!(resumed.lines.unmatched_stops.is_empty());
    assert!(no_answer_is_complete(&resumed));
}

/// Two launches of one conversation on disk: the earlier one's turn, cut by its close, began
/// after the earlier mark and before the later one. The latest mark decides: that turn is
/// history, and the window of the latest launch is at rest.
#[test]
fn the_latest_mark_decides_while_an_earlier_launchs_events_are_on_disk() {
    let cut = "[ConsensFlow m-8 · T-2 · task from @chief]\nGo on.";
    let text = joined(&[
        user_row(0, BRIEF),
        said_row(1, "I am checking."),
        user_row(2, cut),
        said_row(3, "Going on."),
    ]);
    let earlier = format!("{}{}", mark(OK, 2), invoked(OK, 3));
    let later = mark(OK, 4);
    for launches in [[&earlier[..], &later[..]], [&later[..], &earlier[..]]] {
        let resumed = read_launches(OK, &text, &launches);
        assert!(!resumed.in_flight, "{launches:?}");
        assert!(resumed.lines.ended_without_result.is_empty());
    }
}

/// A board turn an earlier launch began and its close cut, with its invocation event still on
/// disk: the next launch's mark puts it in history, so a person's next line, answered and
/// stopped, never ends it with no result.
#[test]
fn a_turn_cut_before_the_mark_is_not_ended_with_no_result_by_the_next_stop() {
    let typed = "Which window am I in?";
    let text = joined(&[
        user_row(0, BRIEF),
        said_row(1, "I am checking."),
        user_row(2, typed),
        said_row(3, "The worker window."),
    ]);
    let earlier = invoked(OK, 1);
    let later = format!("{}{}{}", mark(OK, 2), invoked(OK, 3), stop(OK, typed));
    let over = read_launches(OK, &text, &[&earlier, &later]);
    assert!(!over.in_flight);
    assert!(
        over.lines.ended_without_result.is_empty(),
        "{:?}",
        over.lines.ended_without_result
    );
}

/// The mark is no hook event: it names no conversation the window shows, ends no turn, and a
/// mark of another conversation says nothing of this one.
#[test]
fn the_mark_is_no_event_and_names_no_conversation() {
    let line = mark(OK, 2);
    assert_eq!(crate::agy::window::conversation_in(&line), None);
    assert_eq!(crate::agy::window::latest_in(&line), None);
    let text = joined(&[user_row(0, BRIEF), said_row(1, "I am checking.")]);
    let other = record(read(OK, &text, &mark("another", 2)));
    assert!(
        other.in_flight,
        "another conversation's mark is not this one's"
    );
    let (_home, env) = home_with(OK, &text, &line);
    assert!(
        launch_events(&env).0.is_empty(),
        "the mark carries no payload"
    );
}

/// The prompt earlier builds opened every window on: its exchange stays out of the record, the
/// prompt and agy's reply alike.
#[test]
fn an_old_opening_exchange_gives_no_item() {
    let mut rows = vec![user_row(0, OPENING_OF_EARLIER_BUILDS), said_row(1, "ready")];
    rows.extend([user_row(2, BRIEF), said_row(3, "Done.")]);
    let read = record(read(OK, &joined(&rows), &stop(OK, BRIEF)));
    assert!(
        read.items
            .iter()
            .all(|item| !item.text.contains("ready") && !item.text.contains("Reply with")),
        "{:?}",
        words(&read)
    );
    assert_eq!(read.items.len(), 2, "{:?}", words(&read));
}

/// What a launch's plan counts: one more than the largest step of the transcript; none where
/// there is no transcript.
#[test]
fn the_steps_kept_are_one_more_than_the_largest_step() {
    let text = joined(&[user_row(0, BRIEF), said_row(1, "a"), said_row(7, "b")]);
    let (_home, env) = home_with(OK, &text, "");
    assert_eq!(steps_kept(&env, OK), Some(8));
    assert_eq!(steps_kept(&env, "never-made"), None);
}

/// A Stop an earlier launch left on disk speaks for no turn of the latest: with a mark deciding
/// where the window began, only its own launch's Stops end a turn. A person's line in the resumed
/// window that repeats the words of a line an earlier launch saw stopped is at work until its own
/// Stop (T-2617).
#[test]
fn an_earlier_launchs_stop_does_not_end_a_turn_of_the_marked_launch() {
    let typed = "Go on.";
    let text = joined(&[
        user_row(0, typed),
        said_row(1, "Going on."),
        user_row(2, typed),
        said_row(3, "Going on again."),
    ]);
    let earlier = format!("{}{}", invoked(OK, 1), stop(OK, typed));
    let later = format!("{}{}", mark(OK, 2), invoked(OK, 3));
    let stopped = format!("{later}{}", stop(OK, typed));
    for first in [true, false] {
        let order = |later: &str| -> Vec<String> {
            let both = [earlier.clone(), later.to_owned()];
            if first {
                both.to_vec()
            } else {
                both.into_iter().rev().collect()
            }
        };
        let launches = order(&later);
        let launches: Vec<&str> = launches.iter().map(String::as_str).collect();
        assert!(
            read_launches(OK, &text, &launches).in_flight,
            "{launches:?}"
        );
        let launches = order(&stopped);
        let launches: Vec<&str> = launches.iter().map(String::as_str).collect();
        assert!(
            !read_launches(OK, &text, &launches).in_flight,
            "its own Stop ends it: {launches:?}"
        );
    }
}

/// An empty transcript is no conversation kept: its window opens afresh, never resumed on a
/// conversation with no step to mark where it began (T-2617).
#[test]
fn an_empty_transcript_is_not_kept() {
    let (_home, env) = home_with(OK, "", "");
    assert_eq!(transcript_kept(&env, OK), Ok(false));
    let (_home, env) = home_with(OK, &joined(&[user_row(0, BRIEF)]), "");
    assert_eq!(transcript_kept(&env, OK), Ok(true));
}
