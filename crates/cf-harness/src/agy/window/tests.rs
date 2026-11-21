use super::*;

#[test]
fn the_conversation_is_the_first_an_event_names_at_its_top_or_in_its_payload() {
    assert_eq!(conversation_in(""), None);
    assert_eq!(
        conversation_in("{\"event\":\"Stop\",\"payload\":\"x\"}\n{\"event\":\"SessionStart\",\"payload\":{\"conversation_id\":\"c-1\"}}\n"),
        Some("c-1".to_owned())
    );
    assert_eq!(
        conversation_in(
            "{\"event\":\"SessionStart\",\"conversationId\":\"c-2\",\"payload\":{}}\nnot json\n"
        ),
        Some("c-2".to_owned())
    );
    assert_eq!(
        conversation_in("{\"event\":\"SessionStart\",\"payload\":{\"conversation_id\":\"\"}}"),
        None
    );
}

fn own() -> Vec<String> {
    vec!["/work/proj".to_owned()]
}

fn screen(text: &str) -> Vec<String> {
    text.lines().map(str::to_owned).collect()
}

/// The last rows of `live/trust`, as agy drew them.
const TRUST_ON_YES: &str = "Accessing workspace:\n\n/work/proj\n\nDo you trust the contents of this project?\n\nAntigravity CLI requires permission to read, edit, and execute files here.\n\n> Yes, I trust this folder\n  No, exit\n\n  ↑/↓ Navigate · enter Confirm";

#[test]
fn the_trust_dialog_is_answered_toward_yes_by_the_key_its_choice_needs() {
    assert_eq!(
        trust_question(&screen(TRUST_ON_YES), &own()),
        Some(Question::Toward(ENTER))
    );
    let on_no = TRUST_ON_YES
        .replace("> Yes, I trust", "  Yes, I trust")
        .replace("  No, exit", "> No, exit");
    assert_eq!(
        trust_question(&screen(&on_no), &own()),
        Some(Question::Toward(DOWN))
    );
    assert_eq!(
        trust_question(&screen("> hello\n? for shortcuts"), &own()),
        None
    );
}

/// The footers of `live/ok`: at rest `? for shortcuts`, at work `esc to cancel` over the
/// spinner's line.
#[test]
fn a_window_is_at_rest_by_its_footer_and_not_while_it_works_or_asks_to_trust() {
    let rest = "──────\n>\n──────\n? for shortcutsauto · GPT-OSS 120B (Medium)";
    let work = "⣷  Generating...\n──────\n>\n──────\nesc to cancelauto · GPT-OSS 120B (Medium)";
    assert!(at_rest(&screen(rest)));
    assert!(!at_rest(&screen(work)));
    // A redraw caught halfway can show both footers: the work sign wins.
    assert!(!at_rest(&screen(&format!("{work}\n{rest}"))));
    assert!(!at_rest(&screen(TRUST_ON_YES)));
    assert!(!at_rest(&[]));
}

// ---- review T-1881: blockers 6, 7 and 8 ----

use std::path::Path;

use serde_json::json;

use crate::contract::InputBox;
use crate::testing::{finished, Answer, Fakes, ScriptedHost};

fn pane() -> Pane {
    Pane {
        id: "p1-agy-1".to_owned(),
        generation: 1,
    }
}

const RULE: &str = "────────────────────────────────────────────────────────";
const REST_FOOTER: &str = "? for shortcutsauto · GPT-OSS 120B (Medium)";

struct Home {
    env: Env,
    fakes: Fakes,
    // Last: a temporary folder is removed after the fields that hold files in it.
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let env = Env::from_vars([("HOME", dir.path().to_str().unwrap())]);
        let fakes = Fakes::new(&env);
        Self { env, fakes, dir }
    }

    fn events(&self) -> PathBuf {
        self.dir.path().join("events.jsonl")
    }

    fn window(&self, session: Option<&str>) -> AgyWindow {
        let services = self.fakes.services(&self.env, Path::new(""));
        AgyWindow::new(&services, session, self.events(), 30_000, "/work/proj")
    }

    /// The hook's word that the window shows conversation `id`.
    fn hook_said(&self, id: &str) {
        let line = json!({"event": "SessionStart", "payload": {"conversationId": id}});
        let mut text = fs::read_to_string(self.events()).unwrap_or_default();
        text.push_str(&format!("{line}\n"));
        fs::write(self.events(), text).unwrap();
    }
}

fn snapshot(lines: &[&str]) -> Answer {
    Answer::Now(Ok(
        json!({ "ok": true, "bottom": lines, "unsent": false, "typed": 0 }),
    ))
}

/// A sentence that quotes a footer's words is no footer: the footer is the line that begins
/// with them (`live/ok`: `? for shortcuts` at rest, `esc to cancel` at work).
#[test]
fn a_sentence_that_quotes_a_footers_words_does_not_move_the_windows_state() {
    let help = "Press esc to cancel a turn, or ? for shortcuts, any time.";
    let at_rest_with_help = format!("{help}\n{RULE}\n>\n{RULE}\n{REST_FOOTER}");
    assert!(
        at_rest(&screen(&at_rest_with_help)),
        "help text held delivery"
    );
    let no_footer = format!("{help}\n{RULE}\n>\n{RULE}");
    assert!(!at_rest(&screen(&no_footer)), "a quoted footer made a rest");
    let working = format!("{RULE}\n>\n{RULE}\nesc to cancelauto · GPT-OSS 120B (Medium)");
    assert!(!at_rest(&screen(&working)));
}

#[test]
fn a_quoted_trust_dialog_above_an_idle_footer_is_no_question() {
    let home = Home::new();
    let window = home.window(None);
    let quoted = format!("{TRUST_ON_YES}\n{RULE}\n>\n{RULE}\n{REST_FOOTER}");
    assert_eq!(window.toward_trust(&screen(&quoted)), None);
    assert!(!window.names_trust_choices(&screen(&quoted)));
    // Words under the dialog that are not its own footer: a conversation quoting it, drawn last.
    let said = format!("{TRUST_ON_YES}\nThe model then explained why it asks.");
    assert_eq!(window.toward_trust(&screen(&said)), None);
    // The same dialog as the last thing drawn is the question.
    assert_eq!(
        window.toward_trust(&screen(TRUST_ON_YES)),
        Some(Question::Toward(ENTER))
    );
}

#[test]
fn a_trust_dialog_that_shows_another_folder_is_left_to_the_human() {
    let home = Home::new();
    let window = home.window(None);
    let other = TRUST_ON_YES.replace("/work/proj", "/elsewhere/proj");
    assert_eq!(
        window.toward_trust(&screen(&other)),
        Some(Question::Unplaced)
    );
}

/// What the pane host says of a window whose box holds `typed` (`live/paste`: the box is a `>`
/// between two rules, its next lines indented).
fn box_with(typed: &[&str]) -> Answer {
    let mut lines = vec!["  some earlier output", RULE];
    lines.extend(typed);
    lines.extend([RULE, REST_FOOTER]);
    snapshot(&lines)
}

#[test]
fn the_window_reads_its_input_box_empty_or_holding_a_paste_left_there() {
    let home = Home::new();
    let window = home.window(Some("c-1"));
    let host = ScriptedHost::default();
    host.answer(
        "pane.snapshot",
        [
            box_with(&[">"]),
            box_with(&["> Line one of the paste", "  Line two"]),
            box_with(&["> half a thought"]),
        ],
    );
    let read = || finished(window.input_box(&host, &pane()));
    assert_eq!(read(), Some(InputBox::Empty));
    assert_eq!(read(), Some(InputBox::Holds));
    assert_eq!(read(), Some(InputBox::Holds));
}

/// A resume of a conversation agy does not know opens a new one (facts page): the window was
/// seeded with the requested id and read that one's record while pasting into the new
/// conversation (blocker 8).
#[test]
fn a_window_whose_hook_names_another_conversation_than_it_was_resumed_on_is_held_then_followed() {
    let home = Home::new();
    let window = home.window(Some("old"));
    home.hook_said("new");
    let host = ScriptedHost::default();
    host.answer("pane.snapshot", [box_with(&[">"]), box_with(&[">"])]);
    let ready = finished(window.ready(&host, &pane())).unwrap();
    assert_eq!(ready, Readiness::Held(Held::ShowsAnother));
    assert!(matches!(
        finished(window.deliver(&host, &pane(), "words")).unwrap(),
        Admission::Refused { .. }
    ));
    let seen = finished(window.observe()).unwrap();
    assert_eq!(seen.switched.as_deref(), Some("new"));
    assert!(!seen.settled);
}

#[test]
fn a_window_whose_hook_names_the_conversation_it_was_resumed_on_is_not_switched() {
    let home = Home::new();
    let window = home.window(Some("same"));
    home.hook_said("same");
    let host = ScriptedHost::default();
    host.answer("pane.snapshot", [box_with(&[">"])]);
    assert_eq!(
        finished(window.ready(&host, &pane())).unwrap(),
        Readiness::Ready
    );
    assert_eq!(finished(window.observe()).unwrap().switched, None);
}

// ---- the second reading, T-1885: findings 6, 7 and 8 ----

/// 6: the footer is read in its screen position, the line under the box's lower rule. An answer
/// line that begins with a footer's words, or a quoted footer on a line of its own, is part of
/// the conversation above the box (the probes of the second reading).
#[test]
fn a_conversation_line_that_begins_with_a_footers_words_does_not_hold_a_window_at_rest() {
    for quoted in [
        "esc to cancel a turn, then correct the instruction.",
        "esc to cancel",
        "? for shortcuts",
    ] {
        let at_rest = format!("an answer\n{quoted}\n{RULE}\n>\n{RULE}\n{REST_FOOTER}");
        assert!(at_rest_on(&at_rest), "{quoted:?} held an idle window");
        let working =
            format!("an answer\n{quoted}\n{RULE}\n>\n{RULE}\nesc to cancelauto · GPT-OSS 120B");
        assert!(
            !at_rest_on(&working),
            "{quoted:?} made a working window rest"
        );
    }
    // Words that only mention the footer, as the control sentence does, move nothing.
    let said = format!("Press esc to cancel a turn.\n{RULE}\n>\n{RULE}\n{REST_FOOTER}");
    assert!(at_rest_on(&said));
}

fn at_rest_on(text: &str) -> bool {
    at_rest(&screen(text))
}

/// 7: a pasted note whose second line is a Markdown quotation draws a `>` under the box's own:
/// the box is the last ruled one, so the words under its first line are its paste, not another
/// box (the second reading's blockquote probe read an unknown box and pasted twice).
#[test]
fn a_paste_with_a_quotation_line_is_read_as_the_one_box_that_holds_it() {
    let home = Home::new();
    let window = home.window(Some("c-1"));
    let host = ScriptedHost::default();
    host.answer(
        "pane.snapshot",
        [
            box_with(&["> [board] note for you", "  > a quoted line", "  and more"]),
            box_with(&["> a thought", "  > quoted"]),
        ],
    );
    let read = || finished(window.input_box(&host, &pane()));
    assert_eq!(read(), Some(InputBox::Holds));
    assert_eq!(read(), Some(InputBox::Holds));
    // No box where the last two rules hold no `>` row under the upper one.
    let lines = screen(&format!("{RULE}\nsome words\n{RULE}\n{REST_FOOTER}"));
    assert_eq!(crate::agy::input_box::read(&lines, None), None);
}

/// 7: words left unsent in the box hold the delivery (the board is told once, by the engine's
/// `Held::Unsent` path), and a paste is never written behind them.
#[test]
fn a_window_whose_box_holds_unsent_words_is_held_and_refuses_a_paste() {
    let home = Home::new();
    let window = home.window(Some("c-1"));
    home.hook_said("c-1");
    let host = ScriptedHost::default();
    host.answer(
        "pane.snapshot",
        [
            box_with(&["> half a thought"]),
            box_with(&["> half a thought"]),
            box_with(&[">"]),
        ],
    );
    let ready = finished(window.ready(&host, &pane())).unwrap();
    assert_eq!(ready, Readiness::Held(Held::Unsent));
    let refused = finished(window.deliver(&host, &pane(), "words")).unwrap();
    assert!(matches!(refused, Admission::Refused { .. }), "{refused:?}");
    assert!(
        host.take_asked().iter().all(|(op, _)| op != "pane.write"),
        "nothing was written into the box"
    );
    // The same window with the box empty is ready.
    assert_eq!(
        finished(window.ready(&host, &pane())).unwrap(),
        Readiness::Ready
    );
}

/// 8: a resumed window's id on the command line proves nothing (agy opens a new conversation for
/// an id it does not know). Until its hook has named the conversation it shows, nothing is pasted,
/// its record is not read and the window is not at rest; then the hook decides (held and followed
/// where it names another, free where it names the same).
#[test]
fn a_resumed_window_is_held_until_its_hook_has_named_the_conversation_it_shows() {
    let home = Home::new();
    let window = home.window(Some("old"));
    let host = ScriptedHost::default();
    host.answer("pane.snapshot", [box_with(&[">"])]);
    let ready = finished(window.ready(&host, &pane())).unwrap();
    assert!(
        matches!(ready, Readiness::Held(Held::Because(_))),
        "{ready:?}"
    );
    assert!(matches!(
        finished(window.deliver(&host, &pane(), "words")).unwrap(),
        Admission::Refused { .. }
    ));
    let seen = finished(window.observe()).unwrap();
    assert!(
        seen.reading.is_none() && !seen.settled,
        "no record is read yet"
    );
    // The first hook says it is the same conversation: now the window is free.
    home.hook_said("old");
    host.answer("pane.snapshot", [box_with(&[">"])]);
    assert_eq!(
        finished(window.ready(&host, &pane())).unwrap(),
        Readiness::Ready
    );
    assert_eq!(finished(window.started()).unwrap(), None);
}

/// 8: the start of a resumed window waits for its hook, and follows where it names another
/// conversation; where none is named it fails as a fresh one does.
#[test]
fn a_resumed_window_that_opens_another_conversation_is_followed_by_its_start() {
    let home = Home::new();
    let window = home.window(Some("old"));
    home.hook_said("new");
    assert_eq!(finished(window.started()).unwrap(), Some("new".to_owned()));
    let quiet = Home::new();
    let services = quiet.fakes.services(&quiet.env, Path::new(""));
    let silent = AgyWindow::new(&services, Some("old"), quiet.events(), 0, "/work/proj");
    let failed = finished(silent.started());
    assert!(failed.is_err(), "no hook, no conversation: {failed:?}");
}

/// The engine reads the pane host's tail of the screen, which may begin below the box's lower
/// rule: a footer that is the last line drawn is read as it is (the rig's agy cases held on it).
#[test]
fn a_footer_that_is_the_last_line_of_a_cut_tail_is_read() {
    assert!(at_rest_on(REST_FOOTER));
    assert!(at_rest_on(&format!(">\n{RULE}\n{REST_FOOTER}")));
    assert!(!at_rest_on("esc to cancelauto · GPT-OSS 120B"));
    assert!(!at_rest_on(&format!("{REST_FOOTER}\nan answer line")));
}
