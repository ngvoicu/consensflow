//! A Muse window against a scripted pane host, a manual clock and session logs written
//! where Muse writes them: which session it names, its readiness, a resume Muse would
//! not make, a turn taken back, and a session it was switched to.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::json;

use super::*;
use crate::testing::{finished, Answer, Driver, Fakes, ScriptedHost, EPOCH_MS};

/// The pane the window opened in.
fn pane() -> Pane {
    Pane {
        id: "p1-muse-1".to_owned(),
        generation: 1,
    }
}

/// A home with Muse's data folder in it, and the fakes a window runs on.
struct Home {
    env: Env,
    fakes: Fakes,
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let env = Env::from_vars([
            ("HOME", dir.path().to_str().unwrap()),
            ("XDG_DATA_HOME", dir.path().join("data").to_str().unwrap()),
        ]);
        let fakes = Fakes::new(&env);
        Self { dir, env, fakes }
    }

    fn said(&self) -> PathBuf {
        self.dir.path().join("sessions.jsonl")
    }

    /// A window on `session` where given.
    fn window(&self, session: Option<&str>) -> MuseWindow {
        let services = self.fakes.services(&self.env, Path::new(""));
        MuseWindow::new(&services, session, self.said(), 30_000)
    }

    /// Writes `log` as the session `id`'s, its first lines naming the process `pid`.
    fn log(&self, id: &str, pid: u32, log: &str) {
        let folder = self
            .dir
            .path()
            .join("data/muse/sessions/2026/09/19")
            .join(id);
        fs::create_dir_all(&folder).unwrap();
        let facts = json!({
            "schema_version": 1, "stream": { "kind": "session", "id": id },
            "payload": { "kind": "route_facts", "record": { "cwd": "/work", "pid": pid } },
        });
        fs::write(folder.join("session.jsonl"), format!("{facts}\n{log}")).unwrap();
    }

    /// The hook's word that the window started `id` (`source` how).
    fn hook_said(&self, id: &str, source: &str) {
        let line = json!({ "session": id, "source": source });
        let mut text = fs::read_to_string(self.said()).unwrap_or_default();
        text.push_str(&format!("{line}\n"));
        fs::write(self.said(), text).unwrap();
    }
}

/// A UUIDv7 made `after_ms` after the tests' clock starts.
fn v7(after_ms: i64) -> String {
    let hex = format!("{:012x}", EPOCH_MS + after_ms);
    format!(
        "{}-{}-7000-8000-00000000000{}",
        &hex[..8],
        &hex[8..],
        after_ms % 10
    )
}

const RULE: &str = "──────────────────────────────────────────────────────";

/// What the pane host says of a window whose last lines are `lines`.
fn snapshot(lines: &[&str]) -> Answer {
    Answer::Now(Ok(
        json!({ "ok": true, "bottom": lines, "unsent": false, "typed": 0 }),
    ))
}

/// A window at its prompt, its box holding `typed`.
fn at_prompt(typed: &str) -> Answer {
    let first = format!("❯ {typed}");
    snapshot(&[
        "  Muse Code 1.4.13",
        "",
        "── Voice input (⌥ + v to start) ──────────────────────",
        &first,
        RULE,
        "  echo · /work · YOLO",
    ])
}

fn ok() -> Answer {
    Answer::Now(Ok(json!({ "ok": true })))
}

/// The requests the host was asked, by operation, with a paste's words.
fn asked(host: &ScriptedHost) -> Vec<String> {
    host.take_asked()
        .into_iter()
        .map(|(op, body)| match op.as_str() {
            "pane.write_paste" if body.get("clearFirst").is_some() => format!(
                "paste {} (the box emptied first)",
                body["body"].as_str().unwrap()
            ),
            "pane.write_paste" => format!("paste {}", body["body"].as_str().unwrap()),
            "pane.input" => format!("keys {}", body["bytes"]),
            _ => op,
        })
        .collect()
}

#[test]
fn a_fresh_window_names_the_session_its_own_process_opened_before_any_hook_says_it() {
    let home = Home::new();
    let window = Rc::new(home.window(None));
    window.opened(Some(40_085));
    let host = Rc::new(ScriptedHost::default());
    // Its first message is pasted only once it is ready, and it is held until its
    // session is known: no hook speaks before a first prompt, so the log naming its
    // process is the one way it learns it.
    assert_eq!(
        finished(window.ready(&*host, &pane())),
        Ok(Readiness::Held(Held::Because(HOLD.to_owned())))
    );
    let mut driver = Driver::default();
    let starting = Rc::clone(&window);
    driver.begin(0, async move { starting.started().await });
    assert!(driver.run().is_empty(), "nothing says a session yet");
    // Another process's session, and then the window's own, a second in.
    home.log(&v7(500), 40_086, "");
    home.fakes.time.fire_next(EPOCH_MS + 1_000);
    assert!(driver.run().is_empty());
    let own = v7(900);
    home.log(&own, 40_085, "");
    home.fakes.time.fire_next(EPOCH_MS + 2_000);
    assert_eq!(driver.run(), [(0, Ok(Some(own.clone())))]);
    assert!(asked(&host).is_empty(), "nothing is pasted as it starts");
    host.answer("pane.snapshot", [at_prompt("")]);
    assert_eq!(
        finished(window.ready(&*host, &pane())),
        Ok(Readiness::Ready)
    );
}

#[test]
fn a_fresh_window_whose_process_says_nothing_is_given_up_with_why_and_a_hook_s_word_will_do() {
    let home = Home::new();
    let window = Rc::new(home.window(None));
    let mut driver = Driver::default();
    let starting = Rc::clone(&window);
    driver.begin(0, async move { starting.started().await });
    let mut settled = driver.run();
    while home.fakes.time.fire_next(EPOCH_MS + 31_000) {
        settled.extend(driver.run());
    }
    assert_eq!(
        settled,
        [(
            0,
            Err("Muse never said which session it opened (no log of its process came)".to_owned())
        )]
    );
    assert_eq!(finished(window.came_up()), None, "still nothing");
    // The hook said it since: the window came up after all.
    home.hook_said("01a0bd3d-2800-7000-8000-000000000001", "startup");
    assert_eq!(
        finished(window.came_up()),
        Some(Some("01a0bd3d-2800-7000-8000-000000000001".to_owned()))
    );
}

const PICKER: [&str; 4] = [
    "",
    "  that session is already open in another window — pick another session (held by pid 40913 on",
    "  muse-host.local for 12s; if that window is gone, run `kill 40913` on muse-host.local)",
    "  0 / 0 · 0%  enter resume  esc exit  ctrl+c exit  tab focus sort/filter",
];

#[test]
fn a_resume_muse_will_not_make_for_another_window_is_unfit_in_muse_s_words_and_takes_nothing() {
    let home = Home::new();
    let session = "01a17bc9-e758-77f3-ac8d-a725edf373ae";
    let window = home.window(Some(session));
    window.opened(Some(40_085));
    assert_eq!(finished(window.started()), Ok(None));
    let host = ScriptedHost::default();
    assert!(
        asked(&host).is_empty(),
        "a resumed window knows its session"
    );
    host.answer("pane.snapshot", [snapshot(&PICKER)]);
    let Ok(Readiness::Unfit(why)) = finished(window.ready(&host, &pane())) else {
        panic!("not unfit");
    };
    assert!(
        why.starts_with("Muse did not resume the session: that session is already open"),
        "{why}"
    );
    assert!(why.contains("kill 40913"), "{why}");
    assert_eq!(asked(&host), ["pane.snapshot"]);
}

#[test]
fn a_window_is_ready_at_its_prompt_and_held_before_it_for_another_session_or_for_words_the_human_left(
) {
    let home = Home::new();
    let session = v7(100);
    home.log(&session, 40_085, "");
    let window = home.window(Some(&session));
    window.opened(Some(40_085));
    let host = ScriptedHost::default();
    host.answer(
        "pane.snapshot",
        [snapshot(&["  Muse Code 1.4.13", ""]), at_prompt("")],
    );
    let ready = |host: &ScriptedHost| finished(window.ready(host, &pane())).unwrap();
    assert_eq!(
        ready(&host),
        Readiness::Held(Held::Because(STARTING.to_owned()))
    );
    assert_eq!(ready(&host), Readiness::Ready);
    // The human typed into it: the box on the screen says whether anything is left.
    let typed = |typed: &str| {
        let first = format!("❯ {typed}");
        Answer::Now(Ok(json!({
            "ok": true, "unsent": true, "typed": 3, "typedQuietMs": 6_000, "outputQuietMs": 6_000,
            "bottom": ["── Voice input (⌥ + v to start) ────────", first, RULE, "  echo · YOLO"],
        })))
    };
    host.answer("pane.snapshot", [typed("half a sentence"), typed("")]);
    assert_eq!(ready(&host), Readiness::Held(Held::Unsent));
    // An empty box over the count, with nothing that shows where their keys went (N17).
    assert_eq!(ready(&host), Readiness::Held(Held::Unproven));
    // A session the window started since (a /clear) is not the one it is known on.
    let cleared = v7(5_000);
    home.log(&cleared, 40_085, "");
    assert_eq!(ready(&host), Readiness::Held(Held::ShowsAnother));
    assert!(matches!(
        finished(window.deliver(&host, &pane(), "words")).unwrap(),
        Admission::Refused { .. }
    ));
    let observed = finished(window.observe()).unwrap();
    assert_eq!(observed.switched.as_deref(), Some(cleared.as_str()));
}

/// A log of one turn whose interrupt came before its first word: the run cancelled
/// and its message put back.
fn retracted() -> &'static str {
    include_str!("../../../tests/fixtures/muse/retracted.jsonl")
}

/// The fixture's first turn alone, up to its retract.
fn taken_back() -> String {
    let mut kept = String::new();
    for line in retracted().lines() {
        kept.push_str(line);
        kept.push('\n');
        if line.contains("\"run_retracted\"") {
            break;
        }
    }
    kept
}

#[test]
fn a_turn_taken_back_is_read_so_and_its_box_cleared_before_the_next_paste_only_where_it_holds_words(
) {
    let home = Home::new();
    let session = v7(100);
    home.log(&session, 40_085, &taken_back());
    let window = home.window(Some(&session));
    window.opened(Some(40_085));
    let observed = finished(window.observe()).unwrap();
    assert!(observed.took_back && observed.settled, "{observed:?}");
    let host = ScriptedHost::default();
    host.answer("pane.snapshot", [at_prompt("Stop me before a word.")]);
    host.answer("pane.write_paste", [ok()]);
    let delivered = finished(window.deliver(&host, &pane(), "The next one.")).unwrap();
    assert_eq!(
        delivered,
        Admission::Admitted {
            queued: false,
            paste: None
        }
    );
    assert_eq!(
        asked(&host),
        [
            "pane.snapshot",
            "paste The next one. (the box emptied first)"
        ]
    );
    // Read again taken back, but the box is empty now: Control-C would stop a turn at
    // work there, and nothing is pressed.
    finished(window.observe()).unwrap();
    host.answer("pane.snapshot", [at_prompt("")]);
    host.answer("pane.write_paste", [ok()]);
    finished(window.deliver(&host, &pane(), "Again.")).unwrap();
    assert_eq!(asked(&host), ["pane.snapshot", "paste Again."]);
}

#[test]
fn a_turn_taken_back_whose_box_is_out_of_view_is_refused_in_words_and_nothing_is_pressed_or_pasted()
{
    let home = Home::new();
    let session = v7(100);
    home.log(&session, 40_085, &taken_back());
    let window = home.window(Some(&session));
    window.opened(Some(40_085));
    assert!(finished(window.observe()).unwrap().took_back);
    // A put-back brief taller than the host's last lines: Muse keeps the box's tail in
    // view under its rule, and its first line, with the mark, is out of it (T-829's probe,
    // Muse 1.4.14, 45 lines in a 40-row window).
    let host = ScriptedHost::default();
    host.answer("pane.snapshot", [tall_box()]);
    assert_eq!(
        finished(window.ready(&host, &pane())).unwrap(),
        Readiness::Held(Held::ForHuman(OUT_OF_VIEW.to_owned())),
        "the box is the human's to empty, in words the board shows"
    );
    // The engine asks readiness before every paste, and a cut box is held there, for good, in
    // words: the licence (N6: our put-back with no key of the person's counted is cleared blind
    // where the reader cannot read the box) is never asked of it. Asked again, the hold stands.
    host.answer("pane.snapshot", [tall_box()]);
    assert_eq!(
        finished(window.ready(&host, &pane())).unwrap(),
        Readiness::Held(Held::ForHuman(OUT_OF_VIEW.to_owned())),
    );
    assert_eq!(
        asked(&host),
        ["pane.snapshot", "pane.snapshot"],
        "nothing pressed, nothing pasted"
    );
    // Once the box shows whole again, the paste goes in and empties it first.
    host.answer("pane.snapshot", [at_prompt("Stop me before a word.")]);
    host.answer("pane.write_paste", [ok()]);
    finished(window.deliver(&host, &pane(), "The next one.")).unwrap();
    assert_eq!(
        asked(&host),
        [
            "pane.snapshot",
            "paste The next one. (the box emptied first)"
        ]
    );
}

/// The screen of a window whose box holds a put-back brief taller than the host's last
/// lines: the box's tail under its rule, its first line, with the mark, out of view (T-829's
/// probe, Muse 1.4.14, 45 lines in a 40-row window).
fn tall_box() -> Answer {
    let mut tall = vec!["── Voice input (⌥ + v to start) ──────────────────────".to_owned()];
    tall.extend((9..=45).map(|line| format!("  l{line:02}")));
    tall.extend([RULE.to_owned(), "  echo · /work · YOLO".to_owned()]);
    Answer::Now(Ok(
        json!({ "ok": true, "bottom": tall, "unsent": false, "typed": 0 }),
    ))
}

/// T-931 P2-1: the engine asks readiness before a paste, so the out-of-view box is said
/// there, as the human's to empty ([`Held::ForHuman`], which the board shows): the window
/// waits, in words, for the box to show whole, and goes on by itself once it does.
#[test]
fn a_taken_back_brief_out_of_view_holds_the_window_for_the_human_until_it_shows_whole() {
    let home = Home::new();
    let session = v7(100);
    home.log(&session, 40_085, &taken_back());
    let window = home.window(Some(&session));
    window.opened(Some(40_085));
    assert!(finished(window.observe()).unwrap().took_back);
    let host = ScriptedHost::default();
    host.answer("pane.snapshot", [tall_box()]);
    assert_eq!(
        finished(window.ready(&host, &pane())).unwrap(),
        Readiness::Held(Held::ForHuman(OUT_OF_VIEW.to_owned()))
    );
    // The human emptied the box: it shows whole, and the window is ready again.
    host.answer("pane.snapshot", [at_prompt("")]);
    assert_eq!(
        finished(window.ready(&host, &pane())).unwrap(),
        Readiness::Ready
    );
    // A screen still starting, with no box at all, is no box out of view.
    host.answer("pane.snapshot", [snapshot(&["  Muse Code 1.4.14", ""])]);
    assert_eq!(
        finished(window.ready(&host, &pane())).unwrap(),
        Readiness::Held(Held::Because(STARTING.to_owned()))
    );
}

#[test]
fn the_engine_is_told_the_box_is_empty_only_where_muse_draws_it_empty() {
    let reads_empty = |snapshot: &serde_json::Value| {
        let mut snapshot = snapshot.clone();
        snapshot["seen"] = json!("00000000000000aa");
        snapshot["outputCaughtUp"] = json!(true);
        snapshot["typed"] = json!(0);
        crate::Look::of(&snapshot)
            .is_ok_and(|look| look.reads(Harness::Muse) == crate::BoxReading::Empty)
    };
    let of = |answer: Answer| match answer {
        Answer::Now(Ok(snapshot)) => snapshot,
        _ => unreachable!(),
    };
    assert!(reads_empty(&of(at_prompt(""))));
    assert!(!reads_empty(&of(at_prompt("half a sentence"))));
    // A box whose first line is out of view, and a screen with no box: not empty.
    let tall =
        json!({ "ok": true, "bottom": ["── Voice input ──────────", "  l44", "  l45", RULE] });
    assert!(!reads_empty(&tall));
    assert!(!reads_empty(&of(snapshot(&PICKER))));
}

#[test]
fn a_window_follows_the_session_its_hook_says_it_resumed_into() {
    let home = Home::new();
    let session = v7(100);
    home.log(&session, 40_085, "");
    let window = home.window(Some(&session));
    window.opened(Some(40_085));
    assert_eq!(finished(window.observe()).unwrap().switched, None);
    home.hook_said(&session, "startup");
    assert_eq!(finished(window.observe()).unwrap().switched, None);
    // `/resume` of an older session: only the hook says it.
    let older = "01a00000-0000-7000-8000-000000000009";
    home.hook_said(older, "resume");
    assert_eq!(
        finished(window.observe()).unwrap().switched.as_deref(),
        Some(older)
    );
    window.follow(older);
    assert_eq!(finished(window.observe()).unwrap().switched, None);
    // Its hook greeted it with the role as it began: the engine says nothing more.
    assert!(window.greeted(older));
}

#[test]
fn a_session_the_window_s_process_opens_after_its_hook_spoke_is_the_one_it_shows() {
    let home = Home::new();
    let session = v7(100);
    home.log(&session, 40_085, "");
    let window = home.window(Some(&session));
    window.opened(Some(40_085));
    home.hook_said(&session, "startup");
    // A /clear opens a session at once; its hook speaks only at its first prompt. The
    // session began after the hook's word was written (the clock of both is the
    // machine's).
    use cf_base::time::Clock;
    let now = cf_base::time::SystemClock.now_ms();
    let hex = format!("{:012x}", now + 2_000);
    let cleared = format!("{}-{}-7000-8000-000000000042", &hex[..8], &hex[8..]);
    home.log(&cleared, 40_085, "");
    let observed = finished(window.observe()).unwrap();
    assert_eq!(observed.switched.as_deref(), Some(cleared.as_str()));
}

#[test]
fn a_window_cleared_with_no_hook_and_no_word_of_its_process_is_followed_by_its_log() {
    let home = Home::new();
    let session = v7(100);
    home.log(&session, 40_085, "");
    let window = home.window(Some(&session));
    window.opened(Some(40_085));
    assert_eq!(finished(window.observe()).unwrap().switched, None);
    // `/clear`: a new session started from the window's, its log naming no process, and
    // no SessionStart hook for it (Muse 1.4.13).
    let cleared = v7(4_000);
    let folder = home
        .dir
        .path()
        .join("data/muse/sessions/2026/09/19")
        .join(&cleared);
    fs::create_dir_all(&folder).unwrap();
    let started = json!({
        "schema_version": 1, "stream": { "kind": "session", "id": cleared },
        "payload_type": "session.started",
        "payload": { "kind": "session_started", "previous_session_stream": { "kind": "session", "id": session } },
    });
    fs::write(folder.join("session.jsonl"), format!("{started}\n")).unwrap();
    let observed = finished(window.observe()).unwrap();
    assert_eq!(observed.switched.as_deref(), Some(cleared.as_str()));
    let host = ScriptedHost::default();
    assert_eq!(
        finished(window.ready(&host, &pane())).unwrap(),
        Readiness::Held(Held::ShowsAnother)
    );
    window.follow(&cleared);
    assert_eq!(finished(window.observe()).unwrap().switched, None);
    // No hook greeted it, so it began with no role text: the engine says the role
    // (T-829). The session the window opened on, which its hook greeted, was given it.
    assert!(!window.greeted(&cleared));
    home.hook_said(&session, "startup");
    assert!(window.greeted(&session));
}

/// Integration D1 (T-946), Muse meets chief-meeting's gate: Muse says nothing of a window
/// at rest apart from its record, so the fallback reads it and the board says so; the
/// gate's fresh look before a paste reads its box through Muse's own reader, and as empty
/// where a turn taken back left its message there, which the hand-over empties first; and
/// the trace of a hold says what the host said of the human's input at the readiness
/// that held it.
#[test]
fn muse_is_read_at_rest_by_the_fallback_its_box_by_its_own_reader_and_its_input_by_its_readiness() {
    let home = Home::new();
    let window = home.window(Some(&v7(100)));
    assert!(!window.idle_word());
    let host = ScriptedHost::default();
    assert_eq!(window.human_input(), None, "no readiness has looked yet");
    host.answer("pane.snapshot", [at_prompt("")]);
    assert_eq!(
        finished(window.ready(&host, &pane())).unwrap(),
        Readiness::Ready
    );
    let input = window.human_input().expect("the readiness's snapshot");
    assert_eq!((input.typed, input.unsent), (Some(0), Some(false)));
    // A turn taken back: its message is in the box, which the hand-over empties first.
    let session = v7(200);
    home.log(&session, 40_085, &taken_back());
    let restored = home.window(Some(&session));
    restored.opened(Some(40_085));
    assert!(finished(restored.observe()).unwrap().took_back);
    assert!(restored.stale_paste(), "the hand-over empties it first");
}

/// A Muse chief's last lines at rest after a worker's question (T-1240), as the engine reads them
/// (the pane host's tail: no empty line, and no rule that says no word): the rule that names the
/// voice key, the box's first line after its `❯` (one of Muse's tips, or the words typed there),
/// and the status line under it in the column of the box's words. Muse says nothing of its dialogs,
/// and its screen is all the engine has.
#[test]
fn a_muse_chief_at_rest_after_a_workers_question_shows_no_dialog() {
    use crate::testing::screens::{
        reads_nothing, MUSE_BOX_HOLDING_LINES, MUSE_IDLE_AFTER_QUESTION,
    };
    let home = Home::new();
    let window = home.window(None);
    reads_nothing(
        &window,
        "at rest, its box showing a tip",
        MUSE_IDLE_AFTER_QUESTION,
    );
    reads_nothing(
        &window,
        "two lines typed under a question",
        MUSE_BOX_HOLDING_LINES,
    );
}

#[test]
fn its_card_of_its_quota_is_a_dialog_still() {
    use crate::testing::screens::{reads_a_dialog, MUSE_QUOTA, MUSE_QUOTA_UNFRAMED};
    let home = Home::new();
    let window = home.window(None);
    for (what, card) in [("framed", MUSE_QUOTA), ("unframed", MUSE_QUOTA_UNFRAMED)] {
        let dialog = reads_a_dialog(&window, what, card);
        assert_eq!(
            dialog.options,
            ["Keep going", "Switch to Spark", "Turn on contributor mode"],
            "{what}"
        );
    }
}

/// T-1243's release bar, over the whole corpus (`crate::testing::corpus`): this window reads no screen as a
/// dialog that `5b7acff7f`'s window read as none, reads every screen labelled a dialog as that window did,
/// lets only idle prompts and conversations read less, and reads none of Muse's idle screens as a dialog
/// the engine counts.
#[test]
fn the_muse_window_reads_no_screen_as_a_dialog_that_the_release_head_read_as_none() {
    use crate::testing::corpus::{assert_no_regression, say};
    let home = Home::new();
    let window = home.window(None);
    let audit = assert_no_regression(&window, Harness::Muse, false);
    println!("{}", say(&audit, Harness::Muse));
}

/// T-1243: a numbered reply of the user's, echoed in the conversation with a line of words in its
/// column, under a question of the model's, is the conversation's: `5b7acff7f` read none.
#[test]
fn a_muse_chief_at_rest_after_a_numbered_echo_shows_no_dialog() {
    use crate::testing::screens::{reads_nothing, MUSE_NUMBERED_ECHO_AT_REST};
    let home = Home::new();
    let window = home.window(None);
    reads_nothing(&window, "at rest", MUSE_NUMBERED_ECHO_AT_REST);
}

/// Muse's card of a peer's admission counts down ("expires in …", read from its binary's strings
/// only: no screen of it was recorded), and its window takes nothing out of a dialog until one is
/// (T-1273, T-1277): a time is a word of the request.
#[test]
fn a_muse_window_takes_nothing_out_of_a_dialog_that_counts_down() {
    use crate::contract::Dialog;
    let home = Home::new();
    let window = home.window(None);
    let card = |left: &str| Dialog {
        question: "Let this peer's messages in?".to_owned(),
        detail: vec![format!("peer admission \u{b7} expires in {left}")],
        options: vec!["Yes".to_owned(), "No".to_owned()],
        asks: true,
        prompt_below: false,
        closes_after_s: None,
    };
    assert_eq!(window.dialog_identity(&card("4m 12s")), card("4m 12s"));
    assert_ne!(
        window.dialog_identity(&card("4m 12s")),
        window.dialog_identity(&card("3m 12s"))
    );
}

/// The screen lacks bytes the host has read (N17, T-2132 case 3): the window printed its key's
/// echo in two reads, the cursor move and then the key, and the second is not yet drawn. The box
/// on that screen is not its box. Muse's window holds, never ready and never read empty, and
/// reads it as before once the counts are equal (or where the host gives none).
#[test]
fn a_window_whose_screen_lacks_bytes_the_host_has_read_is_held_and_never_read_empty() {
    let home = Home::new();
    let session = v7(100);
    home.log(&session, 40_085, "");
    let window = home.window(Some(&session));
    window.opened(Some(40_085));
    let host = ScriptedHost::default();
    let counted = |read: u64, drawn: u64, unsent: bool| {
        Answer::Now(Ok(json!({
            "ok": true, "unsent": unsent, "typed": 1, "typedQuietMs": 1_200, "outputQuietMs": 0,
            "outputRead": read, "outputDrawn": drawn, "outputCaughtUp": read == drawn,
            "bottom": ["── Voice input (⌥ + v to start) ────────", "❯ ", RULE, "  echo · YOLO"],
        })))
    };
    let ready = |host: &ScriptedHost| finished(window.ready(host, &pane())).unwrap();
    host.answer(
        "pane.snapshot",
        [
            counted(262, 261, false),
            counted(262, 261, true),
            counted(262, 262, false),
            counted(262, 262, true),
        ],
    );
    assert!(matches!(ready(&host), Readiness::Held(Held::Because(_))));
    assert!(
        matches!(ready(&host), Readiness::Held(_)),
        "a box is not read over a key"
    );
    assert_eq!(ready(&host), Readiness::Ready);
    // With the counts equal the empty box is read empty, and the count holds with no evidence.
    assert_eq!(ready(&host), Readiness::Held(Held::Unproven));
    let look = crate::Look::of(&json!({
        "ok": true, "unsent": true, "typed": 1, "typedQuietMs": 1_200, "outputQuietMs": 0,
        "outputRead": 262, "outputDrawn": 262, "outputCaughtUp": true,
        "screenQuietMs": 1_200, "seen": "00000000000000aa",
        "bottom": ["── Voice input (⌥ + v to start) ────────", "❯ ", RULE, "  echo · YOLO"],
        // The person erased what their box held with a key the count cannot follow.
        "unsentAt": { "pressedOver": { "current": true,
            "bottom": ["── Voice input (⌥ + v to start) ────────", "❯ a word", RULE, "  echo · YOLO"] } },
    }))
    .unwrap();
    assert!(matches!(
        crate::licence_paste(&look, Harness::Muse, crate::BoxState::default(), Some(&[3])),
        crate::PasteLicence::Go {
            read_empty: Some(cf_proto::panes::Evidence::Erased),
            ..
        }
    ));
}

/// A turn taken back, its box shown on a screen that lacks bytes the host has read (N17): the
/// box is neither cleared nor pasted behind on what that screen shows. Nothing is pressed or
/// pasted; with the counts equal, it is cleared and the paste goes in as before.
#[test]
fn a_taken_back_brief_whose_box_is_out_of_view_is_held_not_cleared_blind_while_the_screen_lacks_bytes(
) {
    let home = Home::new();
    let session = v7(100);
    home.log(&session, 40_085, &taken_back());
    let window = home.window(Some(&session));
    window.opened(Some(40_085));
    assert!(finished(window.observe()).unwrap().took_back);
    let host = ScriptedHost::default();
    let counted = |read: u64, drawn: u64| {
        Answer::Now(Ok(json!({
            "ok": true, "unsent": false, "typed": 0,
            "outputRead": read, "outputDrawn": drawn, "outputCaughtUp": read == drawn,
            "bottom": ["── Voice input (⌥ + v to start) ────────", "❯ Stop me before a word.", RULE, "  echo · YOLO"],
        })))
    };
    host.answer("pane.snapshot", [counted(262, 261)]);
    let refused = finished(window.deliver(&host, &pane(), "The next one.")).unwrap();
    assert!(matches!(refused, Admission::Refused { .. }), "{refused:?}");
    assert_eq!(
        asked(&host),
        ["pane.snapshot"],
        "nothing pressed, nothing pasted"
    );
    host.answer("pane.snapshot", [counted(262, 262)]);
    host.answer("pane.write_paste", [ok()]);
    finished(window.deliver(&host, &pane(), "The next one.")).unwrap();
    assert_eq!(
        asked(&host),
        [
            "pane.snapshot",
            "paste The next one. (the box emptied first)"
        ]
    );
}
