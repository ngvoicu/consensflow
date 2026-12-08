use super::*;

#[test]
fn a_child_conversations_stop_does_not_switch_the_window() {
    let events = concat!(
        "{\"event\":\"SessionStart\",\"payload\":{\"conversationId\":\"root\",\"rootConversationId\":\"root\"}}\n",
        "{\"event\":\"PreInvocation\",\"payload\":{\"conversationId\":\"root\",\"rootConversationId\":\"root\"}}\n",
        "{\"event\":\"Stop\",\"payload\":{\"conversationId\":\"child\",\"rootConversationId\":\"root\",\"lastUserInput\":\"\",\"fullyIdle\":true}}\n",
    );
    assert_eq!(latest_in(events).as_deref(), Some("root"));
    let child_then_new = format!(
        "{events}{{\"event\":\"SessionStart\",\"payload\":{{\"conversationId\":\"new\",\"rootConversationId\":\"new\"}}}}\n"
    );
    assert_eq!(latest_in(&child_then_new).as_deref(), Some("new"));
    let child_only = "{\"event\":\"Stop\",\"payload\":{\"conversationId\":\"child\",\"rootConversationId\":\"root\"}}";
    assert_eq!(conversation_in(child_only), None);
}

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

// ---- review T-1881: blockers 6, 7 and 8 ----

use std::path::Path;

use serde_json::json;

use crate::shared::look::{At, BoxReading, Look, PasteLicence};
use crate::testing::{finished, Answer, Fakes, ScriptedHost};

/// A look's word that a paste may go, as the engine hands it over (`deliver_on`).
fn go() -> PasteLicence {
    PasteLicence::Go {
        at: At {
            seen: "seen".to_owned(),
            typed: 0,
        },
        read_empty: None,
        clear_first: None,
        enter_needs_echo: false,
    }
}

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
        AgyWindow::new(&services, session, self.events(), "/work/proj", own())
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

#[test]
fn words_under_a_trust_dialog_that_are_not_its_own_footer_are_no_question() {
    let home = Home::new();
    let window = home.window(None);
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

/// agy's input box at rest, as it draws it.
const BOX: [&str; 4] = [RULE, ">", RULE, REST_FOOTER];

const WORKING_FOOTER: &str = "esc to cancelauto · GPT-OSS 120B (Medium)";

fn drawn(lines: &[&str]) -> Answer {
    snapshot(lines)
}

/// T-1903, 6 and 7 (T-1906): once a conversation exists the screen decides nothing about the
/// window: a quoted footer after a divider, a box holding words, a footer of work, none of it
/// holds a delivery or lets one go, and the window is neither read at rest nor at work by it.
#[test]
fn a_named_conversations_window_is_ready_whatever_its_screen_shows() {
    let home = Home::new();
    let window = home.window(None);
    home.hook_said("c-1");
    window.follow("c-1");
    let host = ScriptedHost::default();
    host.answer("pane.snapshot", [drawn(&BOX)]);
    assert_eq!(
        finished(window.ready(&host, &pane())).unwrap(),
        Readiness::Ready
    );
    let quoted = [
        "The keyboard help follows.",
        RULE,
        "esc to cancel a turn, then correct the instruction.",
        RULE,
        ">",
        RULE,
        REST_FOOTER,
    ];
    let holding = [RULE, "> half a thought", RULE, REST_FOOTER];
    let working = [RULE, ">", RULE, WORKING_FOOTER];
    for lines in [&quoted[..], &holding[..], &working[..]] {
        let host = ScriptedHost::default();
        host.answer("pane.snapshot", [drawn(lines)]);
        assert_eq!(
            finished(window.ready(&host, &pane())).unwrap(),
            Readiness::Ready,
            "{lines:?}"
        );
    }
    // The pane host's own word that a paste is on its way, or that it drew nothing, still holds.
    let host = ScriptedHost::default();
    host.answer(
        "pane.snapshot",
        [Answer::Now(Ok(json!({"ok": true, "pasteInFlight": true})))],
    );
    assert_eq!(
        finished(window.ready(&host, &pane())).unwrap(),
        Readiness::Held(Held::Unsaid)
    );
}

/// Seen live (agy 1.5.20, T-2495): on a first start in a folder agy answers its opening prompt
/// and writes its Stop while the screen still shows the trust dialog it was answered at, and
/// draws its input box some three seconds later: a paste made in between is dropped. A fresh
/// window therefore takes none until its box has been drawn once, whatever else the screen shows
/// (a dialog of consent among it, which an Enter would answer); then the screen decides nothing.
#[test]
fn a_fresh_window_takes_no_paste_until_its_input_box_has_been_drawn() {
    let home = Home::new();
    let window = home.window(None);
    let trusting = [
        "> Yes, I trust this folder",
        "  No, exit",
        "  ↑/↓ Navigate · enter Confirm",
        "                         auto · GPT-OSS 120B (Medium)",
    ];
    let consent = [
        "    [Previous]    >  Done",
        "  ↑/↓ Navigate · enter Confirm",
    ];
    // The box and its footer with a dialog drawn under them: the footer is not the last line, and
    // an Enter would answer the dialog.
    let covered = [
        RULE,
        ">",
        RULE,
        "? for shortcuts                 auto · GPT-OSS 120B",
        "",
        "    [Previous]    >  Done",
        "  ↑/↓ Navigate · enter Confirm",
    ];
    for lines in [&trusting[..], &consent[..], &covered[..], &[][..]] {
        let host = ScriptedHost::default();
        host.answer("pane.snapshot", [drawn(lines)]);
        assert_eq!(
            finished(window.ready(&host, &pane())).unwrap(),
            Readiness::Held(Held::Because(HOLD_UNDRAWN.to_owned())),
            "{lines:?}"
        );
    }
    // The box with its footer, at rest or at work, in the words agy draws them.
    let rest = [
        RULE,
        ">",
        RULE,
        "? for shortcuts                 auto · GPT-OSS 120B",
    ];
    for lines in [&rest[..], &trusting[..]] {
        let host = ScriptedHost::default();
        host.answer("pane.snapshot", [drawn(lines)]);
        assert_eq!(
            finished(window.ready(&host, &pane())).unwrap(),
            Readiness::Ready,
            "{lines:?}"
        );
    }
    let at_work = home.window(None);
    let host = ScriptedHost::default();
    host.answer("pane.snapshot", [drawn(&[RULE, ">", RULE, WORKING_FOOTER])]);
    assert_eq!(
        finished(at_work.ready(&host, &pane())).unwrap(),
        Readiness::Ready
    );
}

/// T-2630: `boxShown` says the box agy takes a message in, its footer at rest (`? for
/// shortcuts`); the footer of a turn at work (`esc to cancel`) is drawn under a box that takes
/// none, and says false. The gate of a fresh window's first paste reads both (the test above):
/// drawn once, at rest or at work, the box has been drawn.
#[test]
fn the_box_is_shown_only_under_the_footer_at_rest() {
    let home = Home::new();
    let window = home.window(None);
    let look = |lines: &[&str]| {
        crate::shared::look::Look::of(&json!({
            "ok": true, "bottom": lines, "typed": 0, "seen": "s", "outputCaughtUp": true
        }))
        .unwrap()
    };
    assert_eq!(window.shows_box(&look(&BOX)), Some(true));
    assert_eq!(
        window.shows_box(&look(&[RULE, ">", RULE, WORKING_FOOTER])),
        Some(false)
    );
    // At work after a turn at rest: the footer drawn last decides.
    assert_eq!(
        window.shows_box(&look(&[
            RULE,
            ">",
            RULE,
            REST_FOOTER,
            "Thinking…",
            WORKING_FOOTER
        ])),
        Some(false)
    );
    assert_eq!(
        window.shows_box(&look(&["Reading the files."])),
        Some(false)
    );
}

/// T-2542: a harness can draw a passing hint under its box's footer (Claude Code 2.1.335 drew
/// "Image in clipboard · ctrl+v to paste" there). A fresh window whose box and footer are drawn,
/// with such a line under them, is ready: the hint is no dialog, and no Enter answers it. A
/// dialog drawn under the footer still holds it.
#[test]
fn a_hint_line_under_the_footer_of_a_fresh_windows_box_does_not_hold_its_first_paste() {
    let home = Home::new();
    let window = home.window(None);
    let hinted = [
        RULE,
        ">",
        RULE,
        "? for shortcuts                 auto · GPT-OSS 120B",
        "                Image in clipboard · ctrl+v to paste",
    ];
    let host = ScriptedHost::default();
    host.answer("pane.snapshot", [drawn(&hinted)]);
    assert_eq!(
        finished(window.ready(&host, &pane())).unwrap(),
        Readiness::Ready,
        "{hinted:?}"
    );
    let fresh = home.window(None);
    let covered = [
        RULE,
        ">",
        RULE,
        "? for shortcuts                 auto · GPT-OSS 120B",
        "Image in clipboard · ctrl+v to paste",
        "    [Previous]    >  Done",
        "  ↑/↓ Navigate · enter Confirm",
    ];
    let host = ScriptedHost::default();
    host.answer("pane.snapshot", [drawn(&covered)]);
    assert_eq!(
        finished(fresh.ready(&host, &pane())).unwrap(),
        Readiness::Held(Held::Because(HOLD_UNDRAWN.to_owned())),
        "{covered:?}"
    );
}

/// T-1903, 7 (T-1906): a delivery is one paste and nothing else asked of the pane: the box is
/// never read, so words drawn in it (a paste's own, a human's) never turn it into a second paste,
/// and the window says it is handed a message once.
#[test]
fn a_delivery_is_one_paste_and_no_other_request_of_the_pane() {
    let home = Home::new();
    let window = home.window(Some("c-1"));
    home.hook_said("c-1");
    assert!(window.sent_once());
    // Its pastes ask the host for no Enter where it draws nothing of them (T-2649).
    assert!(window.enter_needs_echo());
    assert_eq!(
        finished(window.unsent_words(&ScriptedHost::default(), &pane())),
        None
    );
    let boxed = Look::of(
        &json!({"ok": true, "seen": "s", "typed": 0, "outputCaughtUp": true,
        "bottom": [RULE, "> half a thought", RULE, REST_FOOTER]}),
    )
    .unwrap();
    assert_eq!(boxed.reads(window.harness()), BoxReading::Unread);
    let host = ScriptedHost::default();
    host.answer(
        "pane.write_paste",
        [Answer::Now(Ok(json!({"ok": true, "admitted": true})))],
    );
    let admitted = finished(window.deliver_on(&host, &pane(), "words", Some(&go()))).unwrap();
    assert!(
        matches!(admitted, Admission::Admitted { .. }),
        "{admitted:?}"
    );
    let asked: Vec<String> = host.take_asked().into_iter().map(|(op, _)| op).collect();
    assert_eq!(asked, ["pane.write_paste"]);
}

/// T-1903, 8 (T-1906): a window whose hook names another conversation than the one it was resumed
/// on is held and followed; and the identity is the last thing asked before the paste: no read of
/// the pane stands between the check and the write, so a hook that speaks meanwhile cannot let a
/// paste into the wrong conversation.
#[test]
fn a_window_whose_hook_names_another_conversation_than_it_was_resumed_on_is_held_then_followed() {
    let home = Home::new();
    let window = home.window(Some("old"));
    home.hook_said("new");
    let host = ScriptedHost::default();
    host.answer("pane.snapshot", [drawn(&BOX)]);
    let ready = finished(window.ready(&host, &pane())).unwrap();
    assert_eq!(ready, Readiness::Held(Held::ShowsAnother));
    assert!(matches!(
        finished(window.deliver_on(&host, &pane(), "words", Some(&go()))).unwrap(),
        Admission::Refused { .. }
    ));
    assert!(
        host.take_asked()
            .iter()
            .all(|(op, _)| op != "pane.write_paste"),
        "nothing was pasted"
    );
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
    host.answer("pane.snapshot", [drawn(&BOX)]);
    assert_eq!(
        finished(window.ready(&host, &pane())).unwrap(),
        Readiness::Ready
    );
    assert_eq!(finished(window.observe()).unwrap().switched, None);
}

/// The hook that changes the conversation after the window said it ready: the paste is refused
/// by the identity check made at the write, with no pane read between.
#[test]
fn a_hook_that_speaks_after_ready_is_met_at_the_paste() {
    let home = Home::new();
    let window = home.window(Some("c-1"));
    home.hook_said("c-1");
    let host = ScriptedHost::default();
    host.answer("pane.snapshot", [drawn(&BOX)]);
    assert_eq!(
        finished(window.ready(&host, &pane())).unwrap(),
        Readiness::Ready
    );
    home.hook_said("c-2");
    let refused = finished(window.deliver_on(&host, &pane(), "words", Some(&go()))).unwrap();
    assert!(matches!(refused, Admission::Refused { .. }), "{refused:?}");
    assert!(host
        .take_asked()
        .iter()
        .all(|(op, _)| op != "pane.write_paste"));
}

/// The trust dialog is the one thing the screen says (T-1906): before a conversation exists. Once
/// the hook has named one the window is past it, whatever a conversation quotes. The window is
/// past what it asks as it starts once its input box is drawn (T-2606).
#[test]
fn the_screen_is_read_for_the_trust_dialog_only_before_a_conversation_exists() {
    let home = Home::new();
    let window = home.window(None);
    assert!(!window.shows_prompt(&screen(TRUST_ON_YES)));
    assert!(window.names_trust_choices(&screen(TRUST_ON_YES)));
    assert!(window.shows_prompt(&screen(&format!("{RULE}\n>\n{RULE}\n{REST_FOOTER}"))));
    home.hook_said("c-1");
    assert_eq!(window.toward_trust(&screen(TRUST_ON_YES)), None);
    assert!(!window.names_trust_choices(&screen(TRUST_ON_YES)));
}

/// A conversation the hook named whose transcript is not written yet is a window at work on its
/// first message: at rest only by agy's own Stop, never by a record that is not there.
#[test]
fn a_named_window_whose_transcript_is_not_written_yet_is_not_at_rest() {
    let home = Home::new();
    let window = home.window(None);
    home.hook_said("c-1");
    window.follow("c-1");
    let seen = finished(window.observe()).unwrap();
    assert!(!seen.settled, "a record that is not there is no rest");
}

/// T-1929, 7: a message the record holds already, by its header, is never pasted: the window says
/// it is delivered and writes nothing; another message's header in the record is no such proof.
#[test]
fn a_message_the_record_holds_is_never_pasted_again() {
    let home = Home::new();
    let window = home.window(Some("c-1"));
    home.hook_said("c-1");
    let file = crate::agy::record::transcript_in(home.dir.path(), "c-1");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let brief = |id: i64| format!("[ConsensFlow m-{id} \u{b7} T-1 \u{b7} task from @chief]\nWords");
    let user = |text: String| {
        json!({"step_index": 0, "source": "USER_EXPLICIT", "type": "USER_INPUT",
            "status": "DONE", "content": format!("<USER_REQUEST>\n{text}\n</USER_REQUEST>")})
    };
    fs::write(&file, format!("{}\n", user(brief(4)))).unwrap();
    let host = ScriptedHost::default();
    let licence = go();
    let held = finished(window.deliver_on(&host, &pane(), &brief(4), Some(&licence))).unwrap();
    assert!(
        matches!(held, Admission::Admitted { queued: false, .. }),
        "{held:?}"
    );
    assert!(host.take_asked().is_empty(), "nothing was written");
    // Another message of the board is pasted.
    host.answer(
        "pane.write_paste",
        [Answer::Now(Ok(json!({"ok": true, "admitted": true})))],
    );
    finished(window.deliver_on(&host, &pane(), &brief(5), Some(&licence))).unwrap();
    let asked: Vec<String> = host.take_asked().into_iter().map(|(op, _)| op).collect();
    assert_eq!(asked, ["pane.write_paste"]);
}

// ---- T-2606: a window opens with no prompt of ConsensFlow's ----

/// A look at `lines`, as the pane host answers one.
fn ready_at(window: &AgyWindow, lines: &[&str]) -> Readiness {
    let host = ScriptedHost::default();
    host.answer("pane.snapshot", [drawn(lines)]);
    finished(window.ready(&host, &pane())).unwrap()
}

fn paste_into(window: &AgyWindow, text: &str) -> Admission {
    let host = ScriptedHost::default();
    host.answer(
        "pane.write_paste",
        [Answer::Now(Ok(json!({"ok": true, "admitted": true})))],
    );
    finished(window.deliver_on(&host, &pane(), text, Some(&go()))).unwrap()
}

/// agy has no conversation before its first message and names none before: a fresh window is
/// started at once with no conversation, and waits for nothing.
#[test]
fn a_fresh_window_is_started_with_no_conversation() {
    let home = Home::new();
    let window = home.window(None);
    assert_eq!(finished(window.started()).unwrap(), None);
    assert_eq!(window.began(), None);
    assert!(!home.events().exists(), "nothing was waited on");
}

/// A resumed window is known at once, and takes its first paste only once its input box has
/// been drawn, as a fresh one does: no hook speaks before its first message.
#[test]
fn a_resumed_window_takes_no_paste_before_its_box_is_drawn() {
    let home = Home::new();
    let window = home.window(Some("c-1"));
    assert_eq!(finished(window.started()).unwrap(), None);
    assert_eq!(
        ready_at(&window, &[]),
        Readiness::Held(Held::Because(HOLD_UNDRAWN.to_owned()))
    );
    assert_eq!(ready_at(&window, &BOX), Readiness::Ready);
    // Once drawn, the screen decides nothing.
    assert_eq!(ready_at(&window, &[]), Readiness::Ready);
}

/// A fresh window with no conversation yet reads as one with nothing in it: at rest, taking
/// words, with no record and not unnamed.
#[test]
fn a_fresh_window_with_no_conversation_is_at_rest_and_takes_words() {
    let home = Home::new();
    let window = home.window(None);
    let seen = finished(window.observe()).unwrap();
    assert!(seen.reading.is_none());
    assert!(seen.settled && seen.takes_words, "{seen:?}");
    assert!(!seen.unnamed);
    assert_eq!(seen.switched, None);
    assert_eq!(ready_at(&window, &BOX), Readiness::Ready);
}

/// Once its first message is handed in, a fresh window is at work on it until agy names the
/// conversation it made; then its record decides.
#[test]
fn a_window_handed_its_first_message_is_at_work_until_agy_names_the_conversation() {
    let home = Home::new();
    let window = home.window(None);
    assert_eq!(ready_at(&window, &BOX), Readiness::Ready);
    let brief = "[ConsensFlow m-4 \u{b7} T-1 \u{b7} task from @chief]\nWords";
    assert!(matches!(
        paste_into(&window, brief),
        Admission::Admitted { .. }
    ));
    let seen = finished(window.observe()).unwrap();
    assert!(!seen.settled && !seen.takes_words, "{seen:?}");
    home.hook_said("c-1");
    let seen = finished(window.observe()).unwrap();
    assert!(
        !seen.settled,
        "named, not bound yet: still its first message"
    );
    window.follow("c-1");
    let seen = finished(window.observe()).unwrap();
    assert!(seen.reading.is_some(), "the record is read once bound");
    assert!(!seen.settled, "no transcript yet: at work");
}

/// The conversation agy made is said by the first event of the launch's hooks that names one,
/// until the engine has bound it; a resumed window never says one.
#[test]
fn the_conversation_agy_made_is_said_once_its_hook_names_it() {
    let home = Home::new();
    let window = home.window(None);
    assert_eq!(window.began(), None);
    home.hook_said("c-1");
    home.hook_said("c-2");
    assert_eq!(window.began().as_deref(), Some("c-1"));
    window.follow("c-1");
    assert_eq!(window.began(), None, "said until it is followed");
    let resumed = home.window(Some("c-9"));
    assert_eq!(resumed.began(), None);
}

/// A resumed window agy opened on another conversation (an id it lost) looks at rest on its old
/// record until its first message; the first event names the other, and the window shows
/// another: nothing more is pasted and the engine follows it there.
#[test]
fn a_resumed_window_whose_first_event_names_another_conversation_shows_another() {
    let home = Home::new();
    let window = home.window(Some("old"));
    assert_eq!(ready_at(&window, &BOX), Readiness::Ready);
    let seen = finished(window.observe()).unwrap();
    assert_eq!(seen.switched, None);
    assert!(
        seen.reading.is_some(),
        "its record is read from its first look"
    );
    home.hook_said("new");
    assert_eq!(ready_at(&window, &BOX), Readiness::Held(Held::ShowsAnother));
    assert!(matches!(
        paste_into(&window, "words"),
        Admission::Refused { .. }
    ));
    assert_eq!(
        finished(window.observe()).unwrap().switched.as_deref(),
        Some("new")
    );
}

/// The folder trust dialog is read only on a fresh window that has not drawn its box yet: once
/// drawn, a dialog its conversation quotes is no question, though no hook has spoken.
#[test]
fn the_trust_dialog_is_not_read_once_the_box_was_drawn() {
    let home = Home::new();
    let window = home.window(None);
    assert!(window.names_trust_choices(&screen(TRUST_ON_YES)));
    assert_eq!(ready_at(&window, &BOX), Readiness::Ready);
    assert_eq!(window.toward_trust(&screen(TRUST_ON_YES)), None);
    assert!(!window.names_trust_choices(&screen(TRUST_ON_YES)));
    let resumed = home.window(Some("c-1"));
    assert_eq!(resumed.toward_trust(&screen(TRUST_ON_YES)), None);
}
