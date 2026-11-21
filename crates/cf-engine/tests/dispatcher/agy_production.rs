//! agy's production adapter under the real dispatcher and ledger (T-1903's reproductions, rebuilt,
//! T-1906): agy's own record decides, and the screen decides nothing about a turn. A turn of a
//! task begins only where the record holds the board's message, ends only on agy's own end (its
//! Stop hook, or the record's interruption), and its result is that turn's last assistant message;
//! a delivery is one paste and one Enter, never again; the opening exchange the window starts on
//! is never a task's turn.

use std::cell::RefCell;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use cf_engine::testing::{Context, START_MS};
use cf_harness::seams::Time;
use serde_json::{json, Value};

const RULE: &str = "────────────────────────────────────────────────────────";
const FOOT: &str = "? for shortcutsauto · GPT-OSS 120B (Medium)";
const SID: &str = "00000000-0000-4000-8000-000000000009";
const OPENING: &str = "This window was opened by ConsensFlow. Reply with exactly the word: ready";

/// The rows of agy's screen with `body` in its box.
fn rows(body: &str) -> Vec<String> {
    let mut out = vec![RULE.to_owned()];
    for (i, line) in body.split('\n').enumerate() {
        out.push(format!("{}{}", if i == 0 { "> " } else { "  " }, line));
    }
    out.extend([RULE.to_owned(), FOOT.to_owned()]);
    let first = out.len().saturating_sub(cf_proto::panes::BOTTOM_LINES);
    out[first..].to_vec()
}

fn snap(c: &Context, drawn: Vec<String>) {
    let tail = cf_proto::panes::word_tail(drawn.clone(), cf_proto::panes::TAIL_LINES);
    c.host.set_snapshot(json!({
        "bottom": drawn, "tail": tail, "typed": 0, "unsent": false, "pasteInFlight": false,
        "quietMs": 60000, "screenQuietMs": 60000
    }));
}

fn append(file: &Path, row: &Value) {
    writeln!(
        fs::OpenOptions::new().append(true).open(file).unwrap(),
        "{row}"
    )
    .unwrap();
}

/// An agy home: the conversation's transcript, and the file its hooks write.
struct Home {
    transcript: PathBuf,
    events: PathBuf,
    // Last: a temporary folder is removed after the fields that hold files in it.
    root: tempfile::TempDir,
}

impl Home {
    /// The launch numbered `launch` has its hook say the window shows `SID`, whose record holds
    /// the opening exchange the window starts on and agy's Stop for it.
    fn opened(launch: usize) -> Self {
        let root = tempfile::tempdir().unwrap();
        let transcript = root.path().join("transcript.jsonl");
        let events = Context::agy_events(root.path(), launch);
        fs::create_dir_all(events.parent().unwrap()).unwrap();
        fs::write(&transcript, "").unwrap();
        fs::write(&events, "").unwrap();
        let home = Self {
            transcript,
            events,
            root,
        };
        home.hook("SessionStart", OPENING);
        home.user(0, OPENING);
        home.say(1, "ready");
        home.hook("Stop", OPENING);
        home
    }

    fn path(&self) -> &Path {
        self.root.path()
    }

    fn hook(&self, event: &str, input: &str) {
        let mut payload = json!({
            "conversationId": SID, "transcriptPath": self.transcript, "lastUserInput": input,
            "hookEventName": event,
        });
        if event == "Stop" {
            payload["fullyIdle"] = json!(true);
            payload["continuationActive"] = json!(false);
            payload["terminationReason"] = json!("NO_TOOL_CALL");
        }
        append(&self.events, &json!({"event": event, "payload": payload}));
    }

    fn user(&self, step: usize, text: &str) {
        append(
            &self.transcript,
            &json!({"step_index": step, "source": "USER_EXPLICIT", "type": "USER_INPUT",
                "status": "DONE", "content": format!("<USER_REQUEST>\n{text}\n</USER_REQUEST>")}),
        );
    }

    fn say(&self, step: usize, content: &str) {
        append(
            &self.transcript,
            &json!({"step_index": step, "type": "PLANNER_RESPONSE", "source": "MODEL",
                "status": "DONE", "content": content}),
        );
    }
}

fn engine(home: &Home) -> Context {
    let mut c = Context::new();
    c.with_production_agy(home.path());
    c
}

fn pastes_of(c: &Context) -> Rc<RefCell<Vec<String>>> {
    let pastes = Rc::new(RefCell::new(Vec::<String>::new()));
    let wrote = Rc::clone(&pastes);
    *c.host.on_request.borrow_mut() = Some(Rc::new(move |op, body| {
        if op == "pane.write_paste" {
            wrote
                .borrow_mut()
                .push(body["body"].as_str().unwrap().to_owned());
        }
    }));
    pastes
}

fn enters(c: &Context) -> usize {
    c.host
        .inputs()
        .iter()
        .filter(|body| body["bytes"] == json!([13]))
        .count()
}

fn passes(c: &Context, times: usize) {
    for _ in 0..times {
        c.pass().unwrap();
    }
}

fn agy_chief(c: &Context, directory: &Path) -> i64 {
    c.open_project(json!({"directory": directory, "name": "agy-chief",
        "chief": {"harness": "agy", "model": "gpt-oss-120b-medium"}, "staff": []}))
        .unwrap()
        .unwrap()
        .id
}

/// A note pasted into the chief's window with the header visible and no receipt in the record:
/// one paste and one Enter at the hand-over, then no other, whatever the box shows (T-1885, 7).
fn one_paste(label: &str, body: &str) {
    let home = Home::opened(1);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = agy_chief(&c, home.path());
    passes(&c, 3);
    let pastes = pastes_of(&c);
    let note = c.note_from_consensflow(project, "chief", body);
    passes(&c, 3);
    assert_eq!(
        pastes.borrow().len(),
        1,
        "{label}: the first paste, state {} warnings {:?}",
        c.message(note.id).state,
        c.log.warnings.borrow()
    );
    let sent = pastes.borrow()[0].clone();
    // (A window on Windows is pasted the console's text of it: its first line is the same.)
    let first_line = body.lines().next().unwrap();
    assert!(sent.contains(&format!("[ConsensFlow m-{}", note.id)) && sent.contains(first_line));
    let entered = enters(&c);
    snap(&c, rows(&sent));
    // Past the time the engine gave a paste's Enter again, then past its whole arrival window.
    for wait in [31_000, 200_000] {
        c.advance(wait);
        passes(&c, 4);
        assert_eq!(pastes.borrow().len(), 1, "{label}: pasted again");
        assert_eq!(enters(&c), entered, "{label}: Enter pressed again");
    }
    assert_eq!(
        c.message(note.id).state,
        "delivering",
        "{label}: held for its receipt, never given up"
    );
    let told: Vec<_> = c
        .inbox(c.id(project, "chief"))
        .into_iter()
        .filter(|m| m.body.contains(&format!("m-{}", note.id)) && m.kind == "note")
        .collect();
    assert_eq!(told.len(), 1, "{label}: the chief is told once: {told:?}");
    // The record shows it at last: the delivery is confirmed, nothing pasted.
    home.user(2, &sent);
    passes(&c, 3);
    assert_ne!(c.message(note.id).state, "delivering", "{label}");
    assert_eq!(pastes.borrow().len(), 1, "{label}");
}

#[test]
fn a_note_with_a_quotation_line_is_pasted_and_entered_once() {
    one_paste("blockquote", "Review the next line.\n> quoted text");
}

#[test]
fn a_plain_note_is_pasted_and_entered_once() {
    one_paste("plain", "Review the next line.\nmore text");
}

#[test]
fn a_note_with_a_rule_in_it_is_pasted_and_entered_once() {
    one_paste(
        "rule inside the note",
        &format!("Review the following.\n{RULE}\nLast line."),
    );
}

#[test]
fn a_long_note_clipped_to_the_hosts_view_is_pasted_and_entered_once() {
    let text = (0..50)
        .map(|n| format!("ordinary line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    one_paste("long note", &text);
}

/// A worker whose window has come up, been given a task and shown the brief in its record.
struct Worker {
    c: Context,
    project: i64,
    brief: String,
    // Last, as `Home`'s temporary folder goes after what holds files in it.
    home: Home,
}

fn worker() -> Worker {
    let home = Home::opened(2);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = c
        .open_project(json!({"directory": home.path(), "name": "worker-probe",
            "chief": {"harness": "claude-code", "model": "claude-opus-5"},
            "staff": [{"agent": "zeus", "harness": "agy", "role": "worker", "tier": "standard",
                "model": "gpt-oss-120b-medium"}]}))
        .unwrap()
        .unwrap()
        .id;
    let pastes = pastes_of(&c);
    c.give(project, "zeus", "Report the answer.");
    passes(&c, 3);
    assert_eq!(pastes.borrow().len(), 1, "the worker's first paste");
    let brief = pastes.borrow()[0].clone();
    home.user(2, &brief);
    passes(&c, 3);
    assert_eq!(c.task(project, 1).task.state, "working");
    Worker {
        c,
        project,
        brief,
        home,
    }
}

impl Worker {
    fn stop(&self) {
        self.home.hook("Stop", &self.brief);
    }

    fn outcome(&self) -> (String, Vec<String>) {
        passes(&self.c, 3);
        let thread = self.c.task(self.project, 1);
        (
            thread.task.state,
            thread
                .messages
                .into_iter()
                .filter(|m| m.kind == "result")
                .map(|m| m.body)
                .collect(),
        )
    }
}

fn working() -> (String, Vec<String>) {
    ("working".to_owned(), Vec::new())
}

/// T-1903, 4: a model step with visible words and no call is no end of the turn; agy's Stop is.
#[test]
fn words_with_no_stop_do_not_end_the_turn() {
    let w = worker();
    w.home.say(3, "I am checking the figures.");
    assert_eq!(w.outcome(), working());
    w.stop();
    assert_eq!(
        w.outcome(),
        (
            "done".to_owned(),
            vec!["I am checking the figures.".to_owned()]
        )
    );
}

#[test]
fn thinking_with_blank_content_does_not_end_the_turn() {
    let w = worker();
    append(
        &w.home.transcript,
        &json!({"step_index": 3, "type": "PLANNER_RESPONSE", "source": "MODEL", "status": "DONE",
            "thinking": "Still thinking", "content": " \n "}),
    );
    assert_eq!(w.outcome(), working());
}

/// T-1903, 5: the result is the turn's last assistant message, never an earlier one.
#[test]
fn the_result_is_the_last_of_two_assistant_messages() {
    let w = worker();
    w.home.say(3, "I am checking the figures.");
    w.home.say(4, "The total is seven.");
    w.stop();
    assert_eq!(
        w.outcome(),
        ("done".to_owned(), vec!["The total is seven.".to_owned()])
    );
}

fn tool_rows() -> Vec<Value> {
    let recorded = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../cf-harness/tests/fixtures/agy/live/tool/transcript_full.jsonl"
    ));
    recorded
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn progress_beside_a_call_is_never_the_result() {
    let w = worker();
    let mut tool = tool_rows();
    tool[1]["step_index"] = json!(3);
    tool[1]["content"] = json!("Checking the file now.");
    append(&w.home.transcript, &tool[1]);
    passes(&w.c, 2);
    assert!(
        w.c.finish_task(w.project, 1, "chief").is_err(),
        "Finish accepted tool progress"
    );
    assert_eq!(w.outcome(), working());
    tool[2]["step_index"] = json!(4);
    tool[3]["step_index"] = json!(5);
    append(&w.home.transcript, &tool[2]);
    append(&w.home.transcript, &tool[3]);
    w.stop();
    assert_eq!(
        w.outcome(),
        ("done".to_owned(), vec!["hello_agy".to_owned()])
    );
}

#[test]
fn progress_a_call_step_gains_after_its_result_stays_out_of_the_result() {
    let w = worker();
    let mut tool = tool_rows();
    tool[1]["step_index"] = json!(3);
    tool[2]["step_index"] = json!(4);
    tool[3]["step_index"] = json!(5);
    let mut under_way = tool[1].clone();
    under_way["status"] = json!("ACTIVE");
    append(&w.home.transcript, &under_way);
    append(&w.home.transcript, &tool[2]);
    tool[1]["content"] = json!("Checking the file now.");
    append(&w.home.transcript, &tool[1]);
    append(&w.home.transcript, &tool[3]);
    w.stop();
    assert_eq!(
        w.outcome(),
        ("done".to_owned(), vec!["hello_agy".to_owned()])
    );
}

#[test]
fn a_withdrawn_partial_answer_is_absent_from_the_result() {
    let w = worker();
    append(
        &w.home.transcript,
        &json!({"step_index": 3, "type": "PLANNER_RESPONSE", "source": "MODEL",
            "status": "ACTIVE", "content": "Discarded interim text."}),
    );
    append(
        &w.home.transcript,
        &json!({"step_index": 3, "type": "PLANNER_RESPONSE", "source": "MODEL",
            "status": "DONE", "content": "", "thinking": "Still working."}),
    );
    w.home.say(4, "The total is seven.");
    w.stop();
    assert_eq!(
        w.outcome(),
        ("done".to_owned(), vec!["The total is seven.".to_owned()])
    );
}

/// T-1903, 17: the window's opening exchange (the constant `-i` prompt and agy's reply to it) is
/// never a task's turn, whatever the pane shows and however long the polls: a worker that was
/// handed no board paste posts no result.
fn opening_without_a_receipt(label: &str, screen: &str, gap: bool, historic: bool) {
    let home = Home::opened(2);
    // No exchange yet: the opening is written below, at the time the case says.
    fs::write(&home.transcript, "").unwrap();
    fs::write(&home.events, "").unwrap();
    home.hook("SessionStart", OPENING);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = c
        .open_project(json!({"directory": home.path(), "name": "bootstrap",
            "chief": {"harness": "claude-code", "model": "claude-opus-5"},
            "staff": [{"agent": "zeus", "harness": "agy", "role": "worker", "tier": "standard",
                "model": "gpt-oss-120b-medium"}]}))
        .unwrap()
        .unwrap()
        .id;
    let pastes = pastes_of(&c);
    match screen {
        "draft" => snap(&c, rows("Words already in this box.")),
        "drawing" => snap(&c, vec!["Loading workspace".to_owned()]),
        "paste" => snap(&c, rows("")),
        other => panic!("{other}"),
    }
    c.give(project, "zeus", "Handle these figures.");
    passes(&c, 3);
    let argv = c.host.last("zeus").expect("the worker's pane").argv;
    let opening = argv.windows(2).find(|pair| pair[0] == "-i").unwrap()[1].clone();
    assert_eq!(opening, OPENING);
    if screen == "paste" {
        let held = pastes.borrow();
        assert_eq!(held.len(), 1, "{label}");
        snap(&c, rows(&held[0]));
    }
    c.advance(1_000);
    let at = if historic {
        START_MS - 10_000
    } else {
        c.time.wall_ms()
    };
    append(
        &home.transcript,
        &json!({"step_index": 0, "source": "USER_EXPLICIT", "type": "USER_INPUT",
            "status": "DONE", "created_at": cf_base::time::iso(at),
            "content": format!("<USER_REQUEST>\n{opening}\n</USER_REQUEST>")}),
    );
    append(
        &home.transcript,
        &json!({"step_index": 1, "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "DONE",
            "created_at": cf_base::time::iso(at + 100), "content": "ready"}),
    );
    home.hook("Stop", &opening);
    passes(&c, 2);
    if gap {
        c.advance(181_000);
        c.pass().unwrap();
    } else {
        for _ in 0..20 {
            c.advance(10_000);
            c.pass().unwrap();
        }
    }
    passes(&c, 4);
    let thread = c.task(project, 1);
    let results: Vec<_> = thread
        .messages
        .iter()
        .filter(|m| m.kind == "result")
        .map(|m| m.body.as_str())
        .collect();
    assert!(
        results.is_empty(),
        "{label}: the opening reply is no task's result: {results:?}"
    );
    assert_ne!(thread.task.state, "done", "{label}");
}

#[test]
fn the_opening_reply_is_no_result_beside_a_drafted_box() {
    opening_without_a_receipt("a draft in the box", "draft", false, false);
}

#[test]
fn the_opening_reply_is_no_result_after_a_polling_pause() {
    opening_without_a_receipt("a draft, a pause", "draft", true, false);
}

#[test]
fn the_opening_reply_is_no_result_while_the_pane_still_draws() {
    opening_without_a_receipt("the pane draws", "drawing", false, false);
}

#[test]
fn the_opening_reply_is_no_result_beside_a_paste_with_no_receipt() {
    opening_without_a_receipt("a paste, no receipt", "paste", false, false);
}

#[test]
fn an_opening_reply_from_before_the_launch_is_no_result() {
    opening_without_a_receipt("before the launch", "drawing", false, true);
}

/// T-1903, 6: a conversation line that quotes a footer's words after a divider holds nothing
/// back: the screen is read for the trust prompt alone, so the note goes in.
#[test]
fn a_quoted_footer_after_a_divider_holds_no_delivery() {
    let home = Home::opened(1);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = agy_chief(&c, home.path());
    passes(&c, 3);
    let mut screen = vec![
        "The keyboard help follows.".to_owned(),
        RULE.to_owned(),
        "esc to cancel a turn, then correct the instruction.".to_owned(),
    ];
    screen.extend(rows(""));
    snap(&c, screen);
    let pastes = pastes_of(&c);
    let note = c.note_from_consensflow(project, "chief", "The figures are ready.");
    passes(&c, 3);
    assert_eq!(
        pastes.borrow().len(),
        1,
        "held by a quoted footer: {}",
        c.message(note.id).state
    );
}

// ---- round 2 (T-1906): the Stop is tied by the message's header, and never silently ----

/// A long multi-line brief whose Stop copy differs from the pasted bytes (CRLF, a cut tail) still
/// ends its turn, and the result posts.
#[test]
fn a_stop_that_copies_the_brief_with_crlf_and_a_cut_tail_still_ends_the_turn() {
    let w = worker();
    w.home.say(3, "The total is seven.");
    let cut: String = w.brief.lines().take(2).collect::<Vec<_>>().join("\r\n");
    w.home.hook("Stop", &cut);
    assert_eq!(
        w.outcome(),
        ("done".to_owned(), vec!["The total is seven.".to_owned()])
    );
}

fn chief_notes(c: &Context, project: i64, about: &str) -> Vec<String> {
    c.inbox(c.id(project, "chief"))
        .into_iter()
        .filter(|m| m.kind == "note" && m.body.contains(about))
        .map(|m| m.body)
        .collect()
}

/// A Stop that cannot be tied to the brief: the task stays working, nothing is pasted again, and
/// the chief is told once, however many looks pass.
#[test]
fn a_stop_tied_to_no_message_is_told_once_and_the_task_stays_working() {
    let w = worker();
    let pastes = pastes_of(&w.c);
    w.home.say(3, "The total is seven.");
    w.home.hook("Stop", "[Pasted text #1 +40 lines]");
    assert_eq!(w.outcome(), working());
    for _ in 0..3 {
        w.c.advance(60_000);
        passes(&w.c, 3);
    }
    assert_eq!(w.outcome(), working());
    let told = chief_notes(&w.c, w.project, "cannot tie");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].contains("T-1") && told[0].contains("cf task cancel"),
        "{}",
        told[0]
    );
    assert!(pastes.borrow().is_empty(), "nothing is pasted again");
    // A second unmatched Stop is told too, once.
    w.home.hook("Stop", "another thing");
    passes(&w.c, 3);
    assert_eq!(chief_notes(&w.c, w.project, "cannot tie").len(), 2);
}

/// A brief whose paste never shows in the record: held, pasted once, the chief's one note names
/// the way on, and that way works: the task cancelled and added again starts a new paste.
#[test]
fn the_note_for_a_delivery_with_no_receipt_names_a_way_on_that_cf_allows() {
    let home = Home::opened(2);
    let c = engine(&home);
    snap(&c, rows(""));
    let project = c
        .open_project(json!({"directory": home.path(), "name": "no-receipt",
            "chief": {"harness": "claude-code", "model": "claude-opus-5"},
            "staff": [{"agent": "zeus", "harness": "agy", "role": "worker", "tier": "standard",
                "model": "gpt-oss-120b-medium"}]}))
        .unwrap()
        .unwrap()
        .id;
    let pastes = pastes_of(&c);
    c.give(project, "zeus", "Report the answer.");
    passes(&c, 3);
    assert_eq!(pastes.borrow().len(), 1);
    for wait in [31_000, 200_000] {
        c.advance(wait);
        passes(&c, 4);
    }
    assert_eq!(pastes.borrow().len(), 1, "never pasted twice");
    let told = chief_notes(&c, project, "pasted into @zeus");
    assert_eq!(told.len(), 1, "{told:?}");
    for words in [
        "Look at the window",
        "cf task cancel T-1",
        "cf task add",
        "fresh window",
    ] {
        assert!(told[0].contains(words), "{words}: {}", told[0]);
    }
    // The way on, as `cf` runs it: cancel the task, add it again.
    c.ledger
        .borrow_mut()
        .cancel_task(project, 1, "chief")
        .unwrap();
    c.give(project, "zeus", "Report the answer.");
    for _ in 0..4 {
        c.advance(10_000);
        c.pass().unwrap();
    }
    assert_eq!(c.task(project, 1).task.state, "cancelled");
    assert!(
        !pastes.borrow().is_empty() && pastes.borrow().len() <= 2,
        "the new task is pasted: {}",
        pastes.borrow().len()
    );
}
