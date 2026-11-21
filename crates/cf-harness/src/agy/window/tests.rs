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
