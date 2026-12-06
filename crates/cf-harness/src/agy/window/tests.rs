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
        AgyWindow::new(
            &services,
            session,
            self.events(),
            30_000,
            "/work/proj",
            own(),
        )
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
    assert_eq!(finished(window.started()).unwrap(), Some("c-1".to_owned()));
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
        assert!(window.shows_prompt(&[]), "{lines:?}");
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
    home.hook_said("c-1");
    assert_eq!(finished(window.started()).unwrap(), Some("c-1".to_owned()));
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
    assert_eq!(finished(at_work.started()).unwrap(), Some("c-1".to_owned()));
    let host = ScriptedHost::default();
    host.answer("pane.snapshot", [drawn(&[RULE, ">", RULE, WORKING_FOOTER])]);
    assert_eq!(
        finished(at_work.ready(&host, &pane())).unwrap(),
        Readiness::Ready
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
    home.hook_said("c-1");
    assert_eq!(finished(window.started()).unwrap(), Some("c-1".to_owned()));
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
    assert_eq!(finished(fresh.started()).unwrap(), Some("c-1".to_owned()));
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
    host.answer("pane.snapshot", [drawn(&[">"])]);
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
    host.answer("pane.snapshot", [drawn(&[">"])]);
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
    host.answer("pane.snapshot", [drawn(&[">"])]);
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

/// 8: a resumed window's id on the command line proves nothing (agy opens a new conversation for
/// an id it does not know). Until its hook has named the conversation it shows, nothing is pasted,
/// its record is not read and the window is not at rest; then the hook decides (held and followed
/// where it names another, free where it names the same).
#[test]
fn a_resumed_window_is_held_until_its_hook_has_named_the_conversation_it_shows() {
    let home = Home::new();
    let window = home.window(Some("old"));
    let host = ScriptedHost::default();
    let ready = finished(window.ready(&host, &pane())).unwrap();
    assert!(
        matches!(ready, Readiness::Held(Held::Because(_))),
        "{ready:?}"
    );
    assert!(matches!(
        finished(window.deliver_on(&host, &pane(), "words", Some(&go()))).unwrap(),
        Admission::Refused { .. }
    ));
    assert!(host.take_asked().is_empty(), "the pane is not asked");
    let seen = finished(window.observe()).unwrap();
    assert!(
        seen.reading.is_none() && !seen.settled,
        "no record is read yet"
    );
    // The first hook says it is the same conversation: now the window is free.
    home.hook_said("old");
    host.answer("pane.snapshot", [drawn(&[">"])]);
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
    let silent = AgyWindow::new(
        &services,
        Some("old"),
        quiet.events(),
        0,
        "/work/proj",
        own(),
    );
    let failed = finished(silent.started());
    assert!(failed.is_err(), "no hook, no conversation: {failed:?}");
}

/// The trust dialog is the one thing the screen says (T-1906): before a conversation exists. Once
/// the hook has named one the window is past it, whatever a conversation quotes.
#[test]
fn the_screen_is_read_for_the_trust_dialog_only_before_a_conversation_exists() {
    let home = Home::new();
    let window = home.window(None);
    assert!(!window.shows_prompt(&screen(&format!("{RULE}\n>\n{RULE}\n{REST_FOOTER}"))));
    assert!(window.names_trust_choices(&screen(TRUST_ON_YES)));
    home.hook_said("c-1");
    assert!(window.shows_prompt(&screen(TRUST_ON_YES)));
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
    assert_eq!(finished(window.started()).unwrap(), Some("c-1".to_owned()));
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

// ---- T-2585 part 1: a resumed window's working folder ----

const LAUNCH: &str = "0f1e2d3c-4b5a-4968-8776-655443322110";
const OTHER_LAUNCH: &str = "11111111-2222-4333-8444-555555555555";

/// The agy launches' folder under ConsensFlow's home of `home`, made as a launch makes it.
fn agy_launches(home: &Home) -> PathBuf {
    let root = cf_base::home::config_root(&home.env).unwrap();
    let launches = root.join("integrations").join("agy");
    fs::create_dir_all(&launches).unwrap();
    launches
}

/// The hook's word that the window shows conversation `id`, its working folder `cwd`.
fn hook_said_in(home: &Home, id: &str, cwd: &Path) {
    let line = json!({"event": "PreInvocation", "payload": {
        "conversationId": id, "cwd": cwd.to_str().unwrap(), "initialNumSteps": 3}});
    let mut text = fs::read_to_string(home.events()).unwrap_or_default();
    text.push_str(&format!("{line}\n"));
    fs::write(home.events(), text).unwrap();
}

/// Every path under `root`, as a sorted list.
fn tree(root: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(next) = pending.pop() {
        let Ok(entries) = fs::read_dir(&next) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                pending.push(path.clone());
            }
            all.push(path);
        }
    }
    all.sort();
    all
}

/// A resumed window whose conversation works in an earlier launch's role folder, gone with its
/// window, has it made again, empty and owner-only, once its hook names the conversation: at
/// its start and at a look that it came up.
#[test]
fn a_resumed_window_makes_its_lost_working_folder_again_empty_and_owner_only() {
    for came_up in [false, true] {
        let home = Home::new();
        let role = agy_launches(&home).join(LAUNCH).join("role");
        let window = home.window(Some("c-1"));
        hook_said_in(&home, "c-1", &role);
        if came_up {
            assert_eq!(finished(window.came_up()), Some(None));
        } else {
            assert_eq!(finished(window.started()).unwrap(), None);
        }
        assert!(role.is_dir(), "the working folder is there again");
        assert_eq!(fs::read_dir(&role).unwrap().count(), 0, "and empty");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for folder in [&role, &role.parent().unwrap().to_path_buf()] {
                let mode = fs::metadata(folder).unwrap().permissions().mode() & 0o777;
                assert_eq!(mode, 0o700, "{} is owner-only", folder.display());
            }
        }
    }
}

/// The home named through a link (a temporary folder under `/var`, whose real path is under
/// `/private/var` on the Mac) is the same home: agy's working folder by either spelling is mended.
#[test]
fn a_working_folder_named_by_the_homes_real_path_is_mended() {
    let home = Home::new();
    let launches = agy_launches(&home);
    let real = fs::canonicalize(&launches).unwrap();
    let role = real.join(LAUNCH).join("role");
    let window = home.window(Some("c-1"));
    hook_said_in(&home, "c-1", &role);
    assert_eq!(finished(window.started()).unwrap(), None);
    assert!(launches.join(LAUNCH).join("role").is_dir());
}

/// No path but a launch's role folder under ConsensFlow's agy launches is ever made: not a
/// folder inside it, not one beside it, not one another way up, not another harness's.
#[test]
fn the_mend_makes_no_other_path() {
    let home = Home::new();
    let launches = agy_launches(&home);
    let root = cf_base::home::config_root(&home.env).unwrap();
    let outside = home.dir.path().join("elsewhere");
    let parent = |path: &str| PathBuf::from(path);
    let cwds = [
        launches.join(LAUNCH).join("role").join("deeper"),
        launches.join(LAUNCH).join("other"),
        launches.join(LAUNCH),
        launches.join("not-a-launch-id").join("role"),
        launches.join(LAUNCH.to_uppercase()).join("role"),
        launches
            .join(LAUNCH)
            .join("..")
            .join(OTHER_LAUNCH)
            .join("role"),
        launches.join("..").join("agy").join(LAUNCH).join("role"),
        root.join("integrations")
            .join("claude")
            .join(LAUNCH)
            .join("role"),
        root.join("agy").join(LAUNCH).join("role"),
        outside
            .join("integrations")
            .join("agy")
            .join(LAUNCH)
            .join("role"),
        parent("integrations/agy").join(LAUNCH).join("role"),
        PathBuf::from(format!("{}/{LAUNCH}/role/", launches.display())).join(".."),
    ];
    for cwd in cwds {
        let before = tree(home.dir.path());
        let window = home.window(Some("c-1"));
        let _ = fs::remove_file(home.events());
        hook_said_in(&home, "c-1", &cwd);
        assert_eq!(finished(window.started()).unwrap(), None);
        let made: Vec<PathBuf> = tree(home.dir.path())
            .into_iter()
            .filter(|path| !before.contains(path) && *path != home.events())
            .collect();
        assert!(made.is_empty(), "{} made {made:?}", cwd.display());
    }
}

/// A launch's folder that is a link to elsewhere is not walked through: nothing is made there.
#[cfg(unix)]
#[test]
fn a_launch_folder_that_is_a_link_is_not_walked_through() {
    let home = Home::new();
    let launches = agy_launches(&home);
    let elsewhere = home.dir.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, launches.join(LAUNCH)).unwrap();
    let window = home.window(Some("c-1"));
    hook_said_in(&home, "c-1", &launches.join(LAUNCH).join("role"));
    assert_eq!(finished(window.started()).unwrap(), None);
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
}

/// A fresh window's own role folder is its launch's: nothing is made for it.
#[test]
fn a_fresh_window_makes_no_folder() {
    let home = Home::new();
    let role = agy_launches(&home).join(LAUNCH).join("role");
    let window = home.window(None);
    hook_said_in(&home, "c-1", &role);
    assert_eq!(finished(window.started()).unwrap(), Some("c-1".to_owned()));
    assert!(!role.exists());
}
